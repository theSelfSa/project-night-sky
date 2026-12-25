//! What a theme says about desktop widgets: the frame they sit in, the
//! clock's style, and where they start on a screen (the starter layout).

/// What a widget sits in when its text needs help to be read over the
/// wallpaper (and always, for frames that are part of the look).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WidgetFrame {
    /// Type alone, with a soft shadow; a frosted plate only when needed.
    #[default]
    None,
    /// The wallpaper under it, blurred and tinted.
    Glass,
    /// A solid plate in the theme's armour tones.
    Plate,
    /// Corner brackets and hairlines.
    Hud,
    /// Off-white stock with an ink edge.
    Paper,
}

impl WidgetFrame {
    pub const ALL: [WidgetFrame; 5] = [Self::None, Self::Glass, Self::Plate, Self::Hud, Self::Paper];

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "none" => Self::None,
            "glass" => Self::Glass,
            "plate" => Self::Plate,
            "hud" => Self::Hud,
            "paper" => Self::Paper,
            _ => return None,
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Glass => "glass",
            Self::Plate => "plate",
            Self::Hud => "hud",
            Self::Paper => "paper",
        }
    }
}

/// How the desktop clock is set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ClockStyle {
    /// The time, with the date under it.
    #[default]
    Classic,
    /// Heavy, large figures.
    Bold,
    /// A giant day number, the weekday set upright beside it.
    Poster,
    /// Hours over minutes.
    Stack,
    /// A written hand.
    Script,
    /// Monospaced figures in brackets and ticks.
    Tech,
}

impl ClockStyle {
    pub const ALL: [ClockStyle; 6] = [Self::Classic, Self::Bold, Self::Poster, Self::Stack, Self::Script, Self::Tech];

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "classic" => Self::Classic,
            "bold" => Self::Bold,
            "poster" => Self::Poster,
            "stack" => Self::Stack,
            "script" => Self::Script,
            "tech" => Self::Tech,
            _ => return None,
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Bold => "bold",
            Self::Poster => "poster",
            Self::Stack => "stack",
            Self::Script => "script",
            Self::Tech => "tech",
        }
    }

    /// The style after this one (S in the editor).
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

/// One of the nine zones of a screen: its thirds across and down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Zone {
    /// 0 left, 1 centre, 2 right.
    pub col: u8,
    /// 0 top, 1 middle, 2 bottom.
    pub row: u8,
}

impl Zone {
    pub const fn new(col: u8, row: u8) -> Self {
        Self { col, row }
    }

    pub const ALL: [Zone; 9] = [
        Zone::new(0, 0),
        Zone::new(1, 0),
        Zone::new(2, 0),
        Zone::new(0, 1),
        Zone::new(1, 1),
        Zone::new(2, 1),
        Zone::new(0, 2),
        Zone::new(1, 2),
        Zone::new(2, 2),
    ];

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "top-left" => Self::new(0, 0),
            "top" => Self::new(1, 0),
            "top-right" => Self::new(2, 0),
            "left" => Self::new(0, 1),
            "centre" | "center" => Self::new(1, 1),
            "right" => Self::new(2, 1),
            "bottom-left" => Self::new(0, 2),
            "bottom" => Self::new(1, 2),
            "bottom-right" => Self::new(2, 2),
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match (self.col.min(2), self.row.min(2)) {
            (0, 0) => "top-left",
            (1, 0) => "top",
            (2, 0) => "top-right",
            (0, 1) => "left",
            (1, 1) => "centre",
            (2, 1) => "right",
            (0, 2) => "bottom-left",
            (1, 2) => "bottom",
            _ => "bottom-right",
        }
    }
}

/// One widget of a theme's starter layout: `clock@top-left+2,3*1.5:poster`
/// is the clock in the top-left zone, 2 cells right and 3 down from the
/// zone's corner, at 1.5 times its size, in the Poster style.
#[derive(Clone, Debug, PartialEq)]
pub struct Starter {
    pub widget: String,
    pub zone: Zone,
    pub offset: (i32, i32),
    pub scale: f32,
    pub style: Option<String>,
}

/// The widgets a layout may name.
pub const WIDGETS: [&str; 4] = ["clock", "media", "weather", "calendar"];

/// A starter layout as a theme writes it: entries separated by spaces.
/// Empty is fine (no widgets until you add them).
pub fn parse_layout(raw: &str) -> Result<Vec<Starter>, String> {
    let mut out: Vec<Starter> = Vec::new();
    for entry in raw.split_whitespace() {
        let s = parse_entry(entry)?;
        if out.iter().any(|o| o.widget == s.widget) {
            return Err(format!("\"{}\" is in the layout twice", s.widget));
        }
        out.push(s);
    }
    Ok(out)
}

fn parse_entry(entry: &str) -> Result<Starter, String> {
    let bad = || format!("\"{entry}\" isn't like clock@top-left+2,3*1.5:poster");
    let (widget, rest) = entry.split_once('@').ok_or_else(bad)?;
    if !WIDGETS.contains(&widget) {
        return Err(format!("\"{widget}\" isn't a widget: {}", WIDGETS.join(", ")));
    }
    let (rest, style) = match rest.split_once(':') {
        Some((r, s)) if !s.is_empty() => (r, Some(s.to_string())),
        Some(_) => return Err(bad()),
        None => (rest, None),
    };
    let (rest, scale) = match rest.split_once('*') {
        Some((r, s)) => (r, s.parse::<f32>().ok().filter(|s| s.is_finite() && (0.25..=8.0).contains(s)).ok_or_else(bad)?),
        None => (rest, 1.0),
    };
    // The offset starts at the first sign followed by a digit: zone names
    // have dashes too.
    let (zone, offset) = split_offset(rest).ok_or_else(bad)?;
    let zone = Zone::parse(zone).ok_or_else(|| format!("\"{zone}\" isn't a zone: top-left, top, top-right, left, centre, right, bottom-left, bottom or bottom-right"))?;
    Ok(Starter { widget: widget.to_string(), zone, offset, scale, style })
}

/// `top-left+2,-3` → ("top-left", (2, −3)); a bare zone has no offset.
fn split_offset(text: &str) -> Option<(&str, (i32, i32))> {
    let bytes = text.as_bytes();
    let at = (1..bytes.len()).find(|&i| matches!(bytes[i], b'+' | b'-') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit));
    let Some(at) = at else { return Some((text, (0, 0))) };
    let (zone, nums) = (&text[..at], &text[at..]);
    let (x, y) = nums.split_once(',')?;
    let num = |s: &str| s.trim_start_matches('+').parse::<i32>().ok().filter(|n| n.abs() <= 400);
    Some((zone, (num(x)?, num(y)?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_reads_zones_offsets_scales_and_styles() {
        let l = parse_layout("clock@top-left+2,3*1.5:poster weather@bottom-right-1,-2 media@centre").unwrap();
        assert_eq!(l[0], Starter { widget: "clock".into(), zone: Zone::new(0, 0), offset: (2, 3), scale: 1.5, style: Some("poster".into()) });
        assert_eq!((l[1].zone, l[1].offset, l[1].scale, l[1].style.clone()), (Zone::new(2, 2), (-1, -2), 1.0, None));
        assert_eq!((l[2].zone, l[2].offset), (Zone::new(1, 1), (0, 0)));
        assert_eq!(parse_layout("").unwrap(), Vec::new());
    }

    #[test]
    fn a_bad_layout_says_why() {
        assert!(parse_layout("clock@nowhere").unwrap_err().contains("isn't a zone"));
        assert!(parse_layout("toaster@top").unwrap_err().contains("isn't a widget"));
        assert!(parse_layout("clock@top clock@bottom").unwrap_err().contains("twice"));
        assert!(parse_layout("clock").is_err());
        assert!(parse_layout("clock@top*99").is_err());
        assert!(parse_layout("clock@top:").is_err());
    }

    #[test]
    fn every_style_and_frame_reads_back_its_name() {
        for s in ClockStyle::ALL {
            assert_eq!(ClockStyle::parse(s.id()), Some(s));
        }
        for f in WidgetFrame::ALL {
            assert_eq!(WidgetFrame::parse(f.id()), Some(f));
        }
        for z in Zone::ALL {
            assert_eq!(Zone::parse(z.name()), Some(z));
        }
        assert_eq!(ClockStyle::Tech.next(), ClockStyle::Classic);
    }
}
