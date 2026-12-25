//! What Project Night Sky and its menu helper (`nightsky-menu.exe`) say to each other, over
//! the helper's own standard input and output: no other program can join in.
//!
//! What's said is the user's own (file names, what their apps put in menus).
//! It's never written down: printed for a log, all of it is numbers.

use std::fmt;
use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

/// The longest thing either side takes.
const MOST: u32 = 8 * 1024 * 1024;

/// What Project Night Sky asks of the helper. `id` is the look it's about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Ask {
    /// Reads a menu for something of the helper's own, so the next is quick.
    Warm,
    /// What's at a point of an Explorer window or the desktop, which is then
    /// selected; with no point, what's selected there.
    Look { id: u32, top: isize, at: Option<(i32, i32)> },
    /// Windows' own menu for it.
    Menu { id: u32 },
    /// Where everything selected is.
    Paths { id: u32 },
    /// Runs a line of Windows' own menu.
    Run { id: u32, line: u32 },
    Do { id: u32, verb: Verb },
    /// Nothing more comes of that look.
    Drop { id: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Verb {
    Open,
    Copy,
    Cut,
    Paste,
    /// Into the Recycle Bin, and never any other way.
    Delete,
    Rename,
    Eject,
    Properties,
    Refresh,
    View(View),
    /// By which column, the largest or last first.
    Sort(Column, bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum View {
    ExtraLarge,
    Large,
    Medium,
    Small,
    List,
    Details,
    Tiles,
    Content,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Column {
    Name,
    Date,
    Type,
    Size,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Files,
    Folder,
    Background,
    Drive,
}

/// What's there, and what can be done with it now.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub kind: Kind,
    /// How many are selected.
    pub count: u32,
    /// Where the first is; for a background, the folder itself.
    pub path: String,
    /// The folder they're in.
    pub folder: String,
    pub desktop: bool,
    pub can: Can,
    pub view: Option<View>,
    pub sort: Option<(Column, bool)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Can {
    pub copy: bool,
    pub cut: bool,
    pub delete: bool,
    pub rename: bool,
    /// The clipboard has files for this folder.
    pub paste: bool,
}

impl fmt::Debug for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} x{} {:?}", self.kind, self.count, self.can)
    }
}

/// A line of Windows' own menu.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// 0: a separator.
    pub id: u32,
    pub text: String,
    /// What Windows calls what it does, in small letters, where it says.
    pub verb: String,
    pub off: bool,
    pub tick: bool,
    pub dot: bool,
    /// More lines are behind it; they come by themselves.
    pub more: bool,
}

impl fmt::Debug for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Line({})", self.id)
    }
}

/// A picture as premultiplied BGRA, top row first.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Picture({}x{})", self.width, self.height)
    }
}

/// How something asked for came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Out {
    Done,
    /// What it was for isn't there any more.
    Gone,
    /// It couldn't go into the Recycle Bin, so it was left alone.
    CantRecycle,
    /// You said no, or stopped it.
    Stopped,
    Failed(i32),
}

/// What the helper says.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub enum Say {
    /// It's warm: a look is quick from here on.
    Ready,
    /// Nothing Project Night Sky has a menu for, when there's no place.
    Looked { id: u32, place: Option<Place> },
    /// The menu's lines (`behind` 0), or those behind one of them.
    Lines { id: u32, behind: u32, lines: Vec<Line> },
    /// Everything behind its lines has been read too.
    Full { id: u32 },
    #[serde(skip)]
    Icon { id: u32, line: u32, picture: Picture },
    Paths { id: u32, paths: Vec<String> },
    Ran { id: u32, out: Out },
}

impl fmt::Debug for Say {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Say::Ready => write!(f, "Ready"),
            Say::Looked { id, place } => write!(f, "Looked({id}, {place:?})"),
            Say::Lines { id, behind, lines } => write!(f, "Lines({id}, {} behind {behind})", lines.len()),
            Say::Full { id } => write!(f, "Full({id})"),
            Say::Icon { id, line, picture } => write!(f, "Icon({id}, {line}, {picture:?})"),
            Say::Paths { id, paths } => write!(f, "Paths({id}, {})", paths.len()),
            Say::Ran { id, out } => write!(f, "Ran({id}, {out:?})"),
        }
    }
}

const JSON: u8 = 0;
const ICON: u8 = 1;

fn put(to: &mut impl Write, kind: u8, body: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(body.len() + 5);
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.push(kind);
    frame.extend_from_slice(body);
    to.write_all(&frame)?;
    to.flush()
}

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_string())
}

fn take(from: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    from.read_exact(&mut head)?;
    let len = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    if len > MOST {
        return Err(bad("too long"));
    }
    let mut body = vec![0u8; len as usize];
    from.read_exact(&mut body)?;
    Ok((head[4], body))
}

impl Ask {
    pub fn write(&self, to: &mut impl Write) -> io::Result<()> {
        put(to, JSON, &serde_json::to_vec(self)?)
    }

    /// The next one; an error is the end of it.
    pub fn read(from: &mut impl Read) -> io::Result<Self> {
        match take(from)? {
            (JSON, body) => Ok(serde_json::from_slice(&body)?),
            _ => Err(bad("not an ask")),
        }
    }
}

impl Say {
    pub fn write(&self, to: &mut impl Write) -> io::Result<()> {
        let Say::Icon { id, line, picture } = self else { return put(to, JSON, &serde_json::to_vec(self)?) };
        let mut body = Vec::with_capacity(picture.pixels.len() + 16);
        for n in [*id, *line, picture.width, picture.height] {
            body.extend_from_slice(&n.to_le_bytes());
        }
        body.extend_from_slice(&picture.pixels);
        put(to, ICON, &body)
    }

    pub fn read(from: &mut impl Read) -> io::Result<Self> {
        match take(from)? {
            (JSON, body) => Ok(serde_json::from_slice(&body)?),
            (ICON, body) if body.len() >= 16 => {
                let n = |i: usize| u32::from_le_bytes([body[i], body[i + 1], body[i + 2], body[i + 3]]);
                let picture = Picture { width: n(8), height: n(12), pixels: body[16..].to_vec() };
                if picture.width > 256 || picture.height > 256 || picture.pixels.len() != (picture.width * picture.height * 4) as usize {
                    return Err(bad("not a picture"));
                }
                Ok(Say::Icon { id: n(0), line: n(4), picture })
            }
            _ => Err(bad("not an answer")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place() -> Place {
        Place { kind: Kind::Files, count: 2, path: "C:\\made up\\ä.txt".into(), folder: "C:\\made up".into(), desktop: false, can: Can { copy: true, ..Can::default() }, view: Some(View::Details), sort: Some((Column::Date, true)) }
    }

    #[test]
    fn everything_said_comes_back_as_it_was() {
        let asks = [
            Ask::Warm,
            Ask::Look { id: 1, top: -5, at: Some((-100, 20)) },
            Ask::Look { id: 2, top: 9, at: None },
            Ask::Menu { id: 1 },
            Ask::Run { id: 1, line: 0x7FFE },
            Ask::Do { id: 1, verb: Verb::Sort(Column::Size, true) },
            Ask::Do { id: 1, verb: Verb::View(View::Tiles) },
            Ask::Drop { id: 1 },
        ];
        let mut wire = Vec::new();
        for a in &asks {
            a.write(&mut wire).unwrap();
        }
        let mut from = wire.as_slice();
        for a in &asks {
            assert_eq!(&Ask::read(&mut from).unwrap(), a);
        }
        assert!(Ask::read(&mut from).is_err(), "the end");

        let says = [
            Say::Ready,
            Say::Looked { id: 1, place: Some(place()) },
            Say::Looked { id: 2, place: None },
            Say::Lines { id: 1, behind: 0, lines: vec![Line { id: 3, text: "Öffnen\tEnter".into(), verb: "open".into(), more: true, ..Line::default() }, Line::default()] },
            Say::Icon { id: 1, line: 3, picture: Picture { width: 2, height: 1, pixels: vec![1, 2, 3, 4, 5, 6, 7, 8] } },
            Say::Ran { id: 1, out: Out::Failed(-5) },
        ];
        let mut wire = Vec::new();
        for s in &says {
            s.write(&mut wire).unwrap();
        }
        let mut from = wire.as_slice();
        for s in &says {
            assert_eq!(&Say::read(&mut from).unwrap(), s);
        }
    }

    #[test]
    fn what_makes_no_sense_is_an_error_and_never_a_huge_read() {
        assert!(Say::read(&mut [0xFF, 0xFF, 0xFF, 0xFF, 0].as_slice()).is_err());
        assert!(Say::read(&mut [4, 0, 0, 0, 0, b'n', b'o'].as_slice()).is_err());
        let mut short = Vec::new();
        put(&mut short, ICON, &[0; 15]).unwrap();
        assert!(Say::read(&mut short.as_slice()).is_err());
        let mut lies = Vec::new();
        put(&mut lies, ICON, &[1, 0, 0, 0, 1, 0, 0, 0, 200, 0, 0, 0, 200, 0, 0, 0, 1, 2, 3, 4]).unwrap();
        assert!(Say::read(&mut lies.as_slice()).is_err());
        let mut other = Vec::new();
        put(&mut other, 7, b"{}").unwrap();
        assert!(Ask::read(&mut other.as_slice()).is_err());
    }

    #[test]
    fn nothing_printed_for_a_log_says_a_name() {
        let said = format!(
            "{:?} {:?} {:?}",
            Say::Looked { id: 1, place: Some(place()) },
            Say::Lines { id: 1, behind: 0, lines: vec![Line { id: 3, text: "Secret".into(), ..Line::default() }] },
            Say::Paths { id: 1, paths: vec!["C:\\made up".into()] }
        );
        assert!(!said.contains("made up") && !said.contains("Secret"), "{said}");
    }
}
