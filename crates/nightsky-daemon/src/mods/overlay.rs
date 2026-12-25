//! What a mod's overlay draws, as plain data: Project Night Sky draws it (`island::mod_overlays`),
//! the mod only describes it. Everything is checked here, in the mod's own call,
//! so a mistake raises in the mod with its line and never later in Project Night Sky.

use mlua::{Table, Value as LuaValue};

/// The most overlays one mod may have, shapes in one present, presents a
/// second, characters in one text, and clickable regions.
pub const MOST_OVERLAYS: usize = 4;
pub const MOST_SHAPES: usize = 2000;
pub const MOST_PRESENTS: u32 = 30;
pub const MOST_TEXT: usize = 500;
pub const MOST_REGIONS: usize = 64;
/// No overlay is bigger than this, in pixels at 100%; Project Night Sky also keeps it
/// within its screen.
pub const MOST_SIDE: f32 = 4096.0;

/// A colour: `#RRGGBB[AA]`, or one of the theme's, so a mod follows the theme
/// without knowing it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Colour {
    Rgb(u32, f32),
    Token(Token),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Ink,
    Ink2,
    Surface,
    Line,
    Accent,
    Good,
    Warn,
    Signal,
}

pub const TOKENS: [(&str, Token); 8] = [
    ("ink", Token::Ink),
    ("ink-2", Token::Ink2),
    ("surface", Token::Surface),
    ("line", Token::Line),
    ("accent", Token::Accent),
    ("good", Token::Good),
    ("warn", Token::Warn),
    ("signal", Token::Signal),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

/// One shape, in DIPs from the overlay's top left.
#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    Rect { x: f32, y: f32, w: f32, h: f32, radius: f32, fill: Option<Colour>, stroke: Option<Colour>, width: f32 },
    Line { x1: f32, y1: f32, x2: f32, y2: f32, colour: Colour, width: f32 },
    Text { x: f32, y: f32, text: String, size: f32, weight: u16, mono: bool, align: Align, max_w: Option<f32>, colour: Colour },
    Icon { x: f32, y: f32, name: String, size: f32, colour: Colour },
    /// A progress arc round (x, y): `value` 0..1 of the way round from the top.
    Ring { x: f32, y: f32, radius: f32, value: f32, width: f32, colour: Colour, track: Option<Colour> },
}

/// A clickable area: a click in it reaches the mod as `overlay_click`.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Primary,
    /// The screen of the window in front.
    Focus,
    /// The screen the pointer is on.
    Pointer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Centre,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

const ANCHORS: [(&str, Anchor); 9] = [
    ("top-left", Anchor::TopLeft),
    ("top", Anchor::Top),
    ("top-right", Anchor::TopRight),
    ("left", Anchor::Left),
    ("centre", Anchor::Centre),
    ("right", Anchor::Right),
    ("bottom-left", Anchor::BottomLeft),
    ("bottom", Anchor::Bottom),
    ("bottom-right", Anchor::BottomRight),
];

/// Where an overlay stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    At { x: f32, y: f32, screen: Screen },
    Anchored { anchor: Anchor, margin: f32, screen: Screen },
    /// Over a window, `inset` in from its frame; it follows the window and
    /// is hidden while that's minimized. Its size is the window's.
    Window { id: isize, inset: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub place: Place,
    /// Ignored for a window's overlay, which is the window's size.
    pub w: f32,
    pub h: f32,
    pub clickable: bool,
}

/// An overlay, by its mod and its number in that mod.
pub type Key = (String, u32);

/// What the overlay host is told.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    Open { key: Key, spec: Spec },
    Move { key: Key, spec: Spec },
    /// What was drawn since `clear`, shown at once.
    Present { key: Key, shapes: Vec<Prim>, regions: Vec<Region> },
    Show { key: Key, on: bool },
    Opacity { key: Key, opacity: f32 },
    Close { key: Key },
    /// Every overlay of this mod: it stopped.
    CloseAll { id: String },
}

fn bad(what: &str, why: impl std::fmt::Display) -> mlua::Error {
    mlua::Error::runtime(format!("nightsky.overlay: {what}: {why}"))
}

fn number(t: &Table, key: &str, what: &str) -> mlua::Result<Option<f32>> {
    match t.get::<LuaValue>(key)? {
        LuaValue::Nil => Ok(None),
        LuaValue::Integer(n) => Ok(Some(n as f32)),
        LuaValue::Number(n) if n.is_finite() => Ok(Some(n as f32)),
        _ => Err(bad(what, format!("{key} is a number"))),
    }
}

fn need(t: &Table, key: &str, what: &str) -> mlua::Result<f32> {
    number(t, key, what)?.ok_or_else(|| bad(what, format!("{key} is needed")))
}

fn within(v: f32, low: f32, high: f32, key: &str, what: &str) -> mlua::Result<f32> {
    if (low..=high).contains(&v) { Ok(v) } else { Err(bad(what, format!("{key} is {low} to {high}"))) }
}

fn text(t: &Table, key: &str, what: &str) -> mlua::Result<Option<String>> {
    match t.get::<LuaValue>(key)? {
        LuaValue::Nil => Ok(None),
        LuaValue::String(s) => Ok(Some(s.to_str()?.to_string())),
        _ => Err(bad(what, format!("{key} is text"))),
    }
}

/// Only these keys, so a typo (`colur`) raises instead of drawing in the default.
fn only(t: &Table, keys: &[&str], what: &str) -> mlua::Result<()> {
    for pair in t.pairs::<LuaValue, LuaValue>() {
        let (k, _) = pair?;
        let name = match &k {
            LuaValue::String(s) => s.to_str()?.to_string(),
            _ => return Err(bad(what, "takes a table of named fields")),
        };
        if !keys.contains(&name.as_str()) {
            return Err(bad(what, format!("doesn't take \"{name}\" (it takes {})", keys.join(", "))));
        }
    }
    Ok(())
}

/// `#RRGGBB`, `#RRGGBBAA` or a theme token.
pub fn colour(s: &str) -> Result<Colour, String> {
    if let Some((_, token)) = TOKENS.iter().find(|(n, _)| *n == s) {
        return Ok(Colour::Token(*token));
    }
    let hex = s.strip_prefix('#').filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit())).unwrap_or("");
    let parse = |h: &str| u32::from_str_radix(h, 16).map_err(|_| format!("\"{s}\" isn't a colour"));
    match hex.len() {
        6 => Ok(Colour::Rgb(parse(hex)?, 1.0)),
        8 => Ok(Colour::Rgb(parse(&hex[..6])?, parse(&hex[6..])? as f32 / 255.0)),
        _ => Err(format!("\"{s}\" isn't a colour: #RRGGBB, #RRGGBBAA or one of {}", TOKENS.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", "))),
    }
}

fn colour_of(t: &Table, key: &str, what: &str) -> mlua::Result<Option<Colour>> {
    text(t, key, what)?.map(|s| colour(&s).map_err(|e| bad(what, e))).transpose()
}

fn screen(t: &Table) -> mlua::Result<Screen> {
    Ok(match text(t, "monitor", "new")?.as_deref() {
        None | Some("primary") => Screen::Primary,
        Some("focus") => Screen::Focus,
        Some("pointer") => Screen::Pointer,
        Some(other) => return Err(bad("new", format!("no monitor \"{other}\" (primary, focus, pointer)"))),
    })
}

/// What `nightsky.overlay.new` (and `:move`) take: `{ x, y, w, h }`, `{ anchor,
/// margin, w, h }` or `{ window, inset }`, with `monitor` and `clickable`.
pub fn spec(t: &Table) -> mlua::Result<Spec> {
    only(t, &["x", "y", "w", "h", "anchor", "margin", "window", "inset", "monitor", "clickable"], "new")?;
    let clickable = match t.get::<LuaValue>("clickable")? {
        LuaValue::Nil => false,
        LuaValue::Boolean(b) => b,
        _ => return Err(bad("new", "clickable is true or false")),
    };
    if let Some(id) = number(t, "window", "new")? {
        let inset = within(number(t, "inset", "new")?.unwrap_or(0.0), 0.0, 200.0, "inset", "new")?;
        return Ok(Spec { place: Place::Window { id: id as isize, inset }, w: 0.0, h: 0.0, clickable });
    }
    let w = within(need(t, "w", "new")?, 1.0, MOST_SIDE, "w", "new")?;
    let h = within(need(t, "h", "new")?, 1.0, MOST_SIDE, "h", "new")?;
    let place = match text(t, "anchor", "new")? {
        Some(a) => {
            let anchor = ANCHORS.iter().find(|(n, _)| *n == a).map(|(_, x)| *x).ok_or_else(|| bad("new", format!("no anchor \"{a}\" ({})", ANCHORS.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", "))))?;
            Place::Anchored { anchor, margin: within(number(t, "margin", "new")?.unwrap_or(16.0), 0.0, 2000.0, "margin", "new")?, screen: screen(t)? }
        }
        None => Place::At { x: within(need(t, "x", "new")?, -MOST_SIDE, MOST_SIDE, "x", "new")?, y: within(need(t, "y", "new")?, -MOST_SIDE, MOST_SIDE, "y", "new")?, screen: screen(t)? },
    };
    Ok(Spec { place, w, h, clickable })
}

/// One shape from the table a drawing call takes.
pub fn shape(kind: &str, t: &Table) -> mlua::Result<Prim> {
    let side = |key: &str| -> mlua::Result<f32> { within(need(t, key, kind)?, -MOST_SIDE, MOST_SIDE, key, kind) };
    let width = |default: f32| -> mlua::Result<f32> { within(number(t, "width", kind)?.unwrap_or(default), 0.0, 64.0, "width", kind) };
    Ok(match kind {
        "rect" => {
            only(t, &["x", "y", "w", "h", "radius", "fill", "stroke", "width"], kind)?;
            let (fill, stroke) = (colour_of(t, "fill", kind)?, colour_of(t, "stroke", kind)?);
            if fill.is_none() && stroke.is_none() {
                return Err(bad(kind, "needs a fill, a stroke or both"));
            }
            Prim::Rect { x: side("x")?, y: side("y")?, w: within(need(t, "w", kind)?, 0.0, MOST_SIDE, "w", kind)?, h: within(need(t, "h", kind)?, 0.0, MOST_SIDE, "h", kind)?, radius: within(number(t, "radius", kind)?.unwrap_or(0.0), 0.0, 2000.0, "radius", kind)?, fill, stroke, width: width(1.0)? }
        }
        "line" => {
            only(t, &["x1", "y1", "x2", "y2", "colour", "width"], kind)?;
            Prim::Line { x1: side("x1")?, y1: side("y1")?, x2: side("x2")?, y2: side("y2")?, colour: colour_of(t, "colour", kind)?.unwrap_or(Colour::Token(Token::Ink)), width: width(1.0)? }
        }
        "text" => {
            only(t, &["x", "y", "text", "size", "weight", "font", "align", "max_w", "colour"], kind)?;
            let words = text(t, "text", kind)?.ok_or_else(|| bad(kind, "text is needed"))?;
            if words.chars().count() > MOST_TEXT {
                return Err(bad(kind, format!("at most {MOST_TEXT} characters a call")));
            }
            let weight = match t.get::<LuaValue>("weight")? {
                LuaValue::Nil => 400,
                LuaValue::String(s) => match &*s.to_str()? {
                    "regular" => 400,
                    "medium" => 500,
                    "semibold" => 600,
                    "bold" => 700,
                    other => return Err(bad(kind, format!("no weight \"{other}\" (regular, medium, semibold, bold, or 100 to 900)"))),
                },
                LuaValue::Integer(n) if (100..=900).contains(&n) => n as u16,
                LuaValue::Number(n) if (100.0..=900.0).contains(&n) => n as u16,
                _ => return Err(bad(kind, "weight is regular, medium, semibold, bold, or 100 to 900")),
            };
            let mono = match text(t, "font", kind)?.as_deref() {
                None | Some("ui") => false,
                Some("mono") => true,
                Some(other) => return Err(bad(kind, format!("no font \"{other}\" (ui, mono)"))),
            };
            let align = match text(t, "align", kind)?.as_deref() {
                None | Some("left") => Align::Left,
                Some("centre" | "center") => Align::Centre,
                Some("right") => Align::Right,
                Some(other) => return Err(bad(kind, format!("no align \"{other}\" (left, centre, right)"))),
            };
            let max_w = number(t, "max_w", kind)?.map(|w| within(w, 1.0, MOST_SIDE, "max_w", kind)).transpose()?;
            Prim::Text { x: side("x")?, y: side("y")?, text: words, size: within(number(t, "size", kind)?.unwrap_or(14.0), 8.0, 72.0, "size", kind)?, weight, mono, align, max_w, colour: colour_of(t, "colour", kind)?.unwrap_or(Colour::Token(Token::Ink)) }
        }
        "icon" => {
            only(t, &["x", "y", "name", "size", "colour"], kind)?;
            let name = text(t, "name", kind)?.filter(|n| !n.is_empty() && n.len() <= 40 && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')).ok_or_else(|| bad(kind, "name is an icon's name, like \"check\""))?;
            Prim::Icon { x: side("x")?, y: side("y")?, name, size: within(number(t, "size", kind)?.unwrap_or(16.0), 8.0, 96.0, "size", kind)?, colour: colour_of(t, "colour", kind)?.unwrap_or(Colour::Token(Token::Ink)) }
        }
        "ring" => {
            only(t, &["x", "y", "radius", "value", "width", "colour", "track"], kind)?;
            Prim::Ring { x: side("x")?, y: side("y")?, radius: within(need(t, "radius", kind)?, 1.0, 1000.0, "radius", kind)?, value: within(need(t, "value", kind)?, 0.0, 1.0, "value", kind)?, width: width(3.0)?, colour: colour_of(t, "colour", kind)?.unwrap_or(Colour::Token(Token::Accent)), track: colour_of(t, "track", kind)? }
        }
        _ => return Err(bad(kind, "no such shape")),
    })
}

pub fn region(t: &Table) -> mlua::Result<Region> {
    only(t, &["name", "x", "y", "w", "h"], "region")?;
    let name = text(t, "name", "region")?.filter(|n| !n.is_empty() && n.chars().count() <= 40 && !n.contains(['\n', '\r'])).ok_or_else(|| bad("region", "name is 1 to 40 characters on one line"))?;
    let side = |key: &str| -> mlua::Result<f32> { within(need(t, key, "region")?, 0.0, MOST_SIDE, key, "region") };
    Ok(Region { name, x: side("x")?, y: side("y")?, w: side("w")?, h: side("h")? })
}
