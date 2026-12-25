//! What the island can show, how big each state is and how long it stays.

use std::sync::Arc;
use std::time::{Duration, Instant};

use nightsky_theme::Form;

use crate::island::form;
use crate::island::gfx::{Face, Ruler};
use crate::island::kit::Armed;
use crate::island::{Art, NowPlaying, Tone};
use super::dashboard::PANE;

/// Every state at rest, the same height; and opened up, with a second line.
pub(super) const LOW: f32 = 30.0;
const TWO_LINES: f32 = 42.0;
/// A line more of an opened notice, and the most it has.
const LINE: f32 = 18.0;
const NOTICE_LINES: f32 = 4.0;
/// What a one-line state takes round its words: its icon and margins.
const ROOM: f32 = 54.0;
/// The hardware monitor's width: room for every reading at its widest.
const MONITOR_W: f32 = 446.0;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Content {
    Volume { level: Option<f32>, muted: bool, label: String, right: bool },
    /// A level that changed by itself (the brightness keys), with its icon.
    Level { icon: String, label: String, level: f32 },
    Did { icon: String, label: String },
    Unavailable { label: String, app: String },
    Failed { label: String, reason: String },
    Turn { icon: String, label: String, right: bool },
    Scrub { right: bool, position: Option<f64>, duration: Option<f64> },
    Adjust { icon: String, label: String, value: Option<String>, detail: Option<String> },
    Confirm { icon: String, label: String, armed: Armed },
    NowPlaying(NowPlaying),
    Notice { icon: String, title: String, text: String },
    Context { icon: String, label: String },
    Chip { icon: String, label: String, tone: Tone },
    Clipboard { text: String, image: Option<Arc<Art>> },
    Dashboard,
    /// Only the privacy dots (mic or camera in use, nothing else to show).
    Dots,
    /// The PC is kept awake, and nothing else is on: the mark by itself.
    Awake { until: String },
    /// The pointer came to the top edge with nothing showing: the time.
    Now,
    /// The focus timer, counting down to this moment.
    Timer { until: Instant },
    Tour { icon: String, title: String, text: String, step: u8, steps: u8 },
    /// The virtual desktops, as one is switched to, made, closed or renamed,
    /// or a window moved to one (its app's icon and that desktop's place).
    Space { names: Vec<String>, current: usize, note: Option<String>, moved: Option<(String, usize)> },
    /// Something going on: a download, a call, a session, a countdown.
    Activity(crate::island::ActivityView),
    /// The line of the song sung now, with lyrics on.
    Lyric { text: String },
    /// Files dragged over the island to be held, or just dropped there:
    /// how many the shelf holds.
    Shelf { count: usize, over: bool },
    /// The hardware monitor: processor, memory, graphics, disk and network,
    /// read once a second while it shows.
    Monitor,
}

/// The same kind of state, saying something else: a new notice, chip, song
/// or line, which crosses over rather than changing under you. Levels and
/// positions that move with every notch don't.
pub(super) fn new_words(a: &Content, b: &Content) -> bool {
    match (a, b) {
        (Content::Notice { title: t1, text: x1, .. }, Content::Notice { title: t2, text: x2, .. }) => t1 != t2 || x1 != x2,
        (Content::Chip { label: l1, .. }, Content::Chip { label: l2, .. })
        | (Content::Did { label: l1, .. }, Content::Did { label: l2, .. })
        | (Content::Context { label: l1, .. }, Content::Context { label: l2, .. })
        | (Content::Unavailable { label: l1, .. }, Content::Unavailable { label: l2, .. })
        | (Content::Failed { label: l1, .. }, Content::Failed { label: l2, .. }) => l1 != l2,
        (Content::Shelf { over: o1, .. }, Content::Shelf { over: o2, .. }) => o1 != o2,
        (Content::NowPlaying(a), Content::NowPlaying(b)) => a.title != b.title || a.artist != b.artist,
        (Content::Tour { step: s1, .. }, Content::Tour { step: s2, .. }) => s1 != s2,
        (Content::Clipboard { text: t1, .. }, Content::Clipboard { text: t2, .. }) | (Content::Lyric { text: t1 }, Content::Lyric { text: t2 }) => t1 != t2,
        // Another activity, or this one becoming done, failed or needing you; its
        // numbers moving on change in place.
        (Content::Activity(a), Content::Activity(b)) => a.id != b.id || a.title != b.title || a.phase != b.phase || a.actions != b.actions,
        _ => false,
    }
}

impl Content {
    pub(super) fn kind(&self) -> u8 {
        match self {
            Self::Volume { .. } => 0,
            Self::Did { .. } => 1,
            Self::Unavailable { .. } => 2,
            Self::Turn { .. } => 3,
            Self::Scrub { .. } => 4,
            Self::Adjust { .. } => 5,
            Self::Confirm { .. } => 7,
            Self::NowPlaying(_) => 8,
            Self::Notice { .. } => 9,
            Self::Context { .. } => 10,
            Self::Chip { .. } => 11,
            Self::Clipboard { .. } => 12,
            Self::Dashboard => 13,
            Self::Dots => 14,
            Self::Tour { .. } => 15,
            Self::Failed { .. } => 16,
            Self::Now => 17,
            Self::Timer { .. } => 18,
            Self::Space { .. } => 19,
            Self::Activity(_) => 20,
            Self::Level { .. } => 21,
            Self::Lyric { .. } => 22,
            Self::Shelf { .. } => 23,
            Self::Monitor => 24,
            Self::Awake { .. } => 25,
        }
    }

    /// Its stencilled label and kana, in the armoured forms.
    pub(super) fn tag(&self) -> (&'static str, &'static str) {
        match self {
            Self::Volume { .. } => ("VOLUME", "音量"),
            Self::Level { .. } => ("LEVEL", "水準"),
            Self::Lyric { .. } => ("LYRIC", "歌詞"),
            Self::Shelf { .. } => ("SHELF", "棚"),
            Self::Monitor => ("SYSTEM", "監視"),
            Self::Did { .. } => ("DONE", "実行"),
            Self::Unavailable { .. } => ("N/A", "未設定"),
            Self::Failed { .. } => ("FAULT", "異常"),
            Self::Turn { .. } => ("DRIVE", "操作"),
            Self::Scrub { .. } => ("SEEK", "移動"),
            Self::Adjust { .. } => ("ADJUST", "調整"),
            Self::Confirm { .. } => ("CONFIRM", "確認"),
            Self::Notice { .. } => ("NOTICE", "通知"),
            Self::Chip { .. } => ("STATUS", "状態"),
            Self::Clipboard { .. } => ("COPIED", "複写"),
            Self::Tour { .. } => ("GUIDE", "案内"),
            Self::NowPlaying(_) => ("MEDIA", "再生"),
            Self::Context { .. } => ("NOW", "現在"),
            Self::Now => ("TIME", "時刻"),
            Self::Timer { .. } => ("TIMER", "計時"),
            Self::Space { .. } => ("DESK", "空間"),
            Self::Activity(_) => ("LIVE", "実況"),
            _ => ("", ""),
        }
    }

    /// A change big enough to deserve the doors. Quick answers to the knob
    /// never wait for them.
    pub(super) fn big(&self) -> bool {
        matches!(self, Self::NowPlaying(_) | Self::Notice { .. } | Self::Failed { .. } | Self::Confirm { .. } | Self::Dashboard | Self::Tour { .. } | Self::Clipboard { .. })
    }

    /// Something that wants attention: hazard stripes on the frame.
    pub(super) fn alarm(&self) -> bool {
        matches!(self, Self::Failed { .. } | Self::Confirm { .. }) || matches!(self, Self::Activity(a) if matches!(a.phase, crate::island::Phase::Failed | crate::island::Phase::NeedsYou))
    }

    /// How long a passing state stays after its last update.
    pub(super) fn lifetime(&self) -> Duration {
        Duration::from_millis(match self {
            Self::Volume { .. } | Self::Level { .. } => 1500,
            Self::Did { .. } => 1100,
            Self::Unavailable { .. } => 1600,
            Self::Failed { reason, .. } => 2600 + 20 * reason.len() as u64,
            Self::Turn { .. } => 900,
            Self::Scrub { .. } => 1500,
            Self::NowPlaying(_) | Self::Timer { .. } => 3800,
            Self::Notice { text, .. } => 3000 + 25 * text.len() as u64,
            Self::Context { .. } => 1100,
            Self::Chip { .. } => 1800,
            Self::Clipboard { .. } => 2000,
            Self::Shelf { .. } => 2200,
            Self::Space { note: None, .. } => 1300,
            Self::Space { .. } => 2200,
            _ => 0,
        })
    }
}

/// The body's size for a state: the state's own size plus the form's frame.
pub(super) fn outline_for(form: Form, content: &Content, full: bool, ruler: &Ruler) -> (f32, f32) {
    let (w, h) = size(content, full, ruler);
    let c = form::chrome(form);
    let tag = if content.tag().0.is_empty() { 0.0 } else { form::tag_width(h) };
    (w + tag + c.left + c.right, h + c.top + c.bottom)
}

/// Whether a state has more to show when it's clicked.
pub(super) fn opens(content: &Content) -> bool {
    matches!(content, Content::Activity(_) | Content::Now | Content::Timer { .. } | Content::Notice { .. } | Content::Failed { .. } | Content::NowPlaying(_) | Content::Adjust { .. } | Content::Confirm { .. } | Content::Clipboard { .. } | Content::Scrub { .. })
}

/// A state at rest, always one height; none for what's always shown in full.
pub(super) fn small(content: &Content, ruler: &Ruler) -> Option<(f32, f32)> {
    let words = |text: &str, base: f32, min: f32, max: f32| (base + ruler.width(Face::Label, text)).clamp(min, max);
    Some((
        match content {
            Content::Volume { level: Some(_), .. } | Content::Level { .. } => 240.0,
            Content::Volume { label, .. } => words(label, 84.0, 190.0, 340.0),
            Content::Did { label, .. } => words(label, ROOM, 130.0, 360.0),
            Content::Unavailable { label, app } => words(&unavailable(label, app), ROOM, 200.0, 420.0),
            Content::Failed { label, reason } => words(&joined(label, reason), ROOM, 200.0, 420.0),
            Content::Turn { label, .. } => words(label, 84.0, 170.0, 360.0),
            Content::Scrub { position: Some(_), duration: Some(_), .. } => 320.0,
            Content::Scrub { .. } => 170.0,
            Content::Adjust { label, value, detail, .. } => {
                words(&joined(label, detail.as_deref().unwrap_or_default()), ROOM + value.as_ref().map_or(30.0, |v| value_width(v, ruler)), 200.0, 420.0)
            }
            Content::Confirm { label, .. } => words(&format!("{label}? · click to confirm · turn to cancel"), ROOM, 300.0, 460.0),
            Content::NowPlaying(np) => words(&joined(&np.title, &np.artist), 78.0, 200.0, 340.0),
            Content::Notice { title, text, .. } => words(&joined(title, text), ROOM, 200.0, 420.0),
            Content::Context { label, .. } => words(label, ROOM, 130.0, 300.0),
            Content::Chip { label, .. } => words(label, ROOM, 130.0, 360.0),
            Content::Clipboard { text, .. } => words(text, ROOM, 180.0, 340.0),
            Content::Lyric { text } => words(text, ROOM, 200.0, 460.0),
            Content::Monitor => MONITOR_W,
            Content::Shelf { count, over } => words(&super::shelf_pane::shelf_words(*count, *over), ROOM, 200.0, 420.0),
            Content::Now => 196.0,
            Content::Timer { .. } => 206.0,
            Content::Space { names, current, note, .. } => {
                let words = note.clone().unwrap_or_else(|| names.get(*current).cloned().unwrap_or_default());
                (ROOM + 18.0 + space_marks(names.len()) + ruler.width(Face::Label, &words)).clamp(170.0, 440.0)
            }
            // Room for the icon and its ring, the title, and the value (at its widest).
            Content::Activity(a) => (ROOM + 16.0 + ruler.width(Face::Label, &a.title) + activity_value_room(a, ruler)).clamp(200.0, 440.0),
            Content::Dashboard | Content::Dots | Content::Awake { .. } | Content::Tour { .. } => return None,
        },
        LOW,
    ))
}

/// Whether a state has a one-line form at all.
pub(super) fn has_small(content: &Content) -> bool {
    !matches!(content, Content::Dashboard | Content::Dots | Content::Awake { .. } | Content::Tour { .. })
}

/// What's said when something isn't set: for the app, when one is in front.
pub(super) fn unavailable(label: &str, app: &str) -> String {
    if app.is_empty() { format!("{label} isn't set here") } else { format!("{label} isn't set for {app}") }
}

/// Two parts of a line, or just the first when there's no second.
pub(super) fn joined(first: &str, second: &str) -> String {
    if second.is_empty() { first.to_string() } else { format!("{first} · {second}") }
}

/// The outline each state wants, in DIPs.
pub(super) fn size(content: &Content, full: bool, ruler: &Ruler) -> (f32, f32) {
    if !full {
        if let Some(low) = small(content, ruler) {
            return low;
        }
    }
    let words = |face: Face, s: &str, base: f32, min: f32, max: f32| (base + ruler.width(face, s)).clamp(min, max);
    match content {
        Content::Volume { level: Some(_), .. } | Content::Level { .. } => (240.0, TWO_LINES),
        Content::Volume { label, .. } => (words(Face::Label, label, 84.0, 190.0, 340.0), TWO_LINES),
        Content::Did { label, .. } => (words(Face::Label, label, ROOM, 130.0, 360.0), TWO_LINES),
        Content::Unavailable { label, app } => (words(Face::Small, &unavailable(label, app), ROOM, 200.0, 440.0), TWO_LINES),
        Content::Turn { label, .. } => (words(Face::Label, label, 84.0, 170.0, 360.0), TWO_LINES),
        Content::Scrub { position: Some(_), duration: Some(_), .. } => (320.0, TWO_LINES),
        Content::Scrub { .. } => (170.0, TWO_LINES),
        Content::Adjust { label, value, detail, .. } => {
            let hint = match detail {
                Some(d) => ruler.width(Face::Small, d),
                None if label == "Pointer" => 236.0,
                None => 150.0,
            };
            let text = ruler.width(Face::Label, label).max(hint);
            ((60.0 + text + value.as_ref().map_or(40.0, |v| value_width(v, ruler) + 12.0)).clamp(230.0, 440.0), TWO_LINES)
        }
        Content::Confirm { label, .. } => (words(Face::Label, label, 72.0, 270.0, 400.0), TWO_LINES + 2.0),
        Content::NowPlaying(_) => (340.0, 52.0),
        Content::Failed { label, reason } => ((70.0 + ruler.width(Face::Label, label).max(ruler.width(Face::Small, reason))).clamp(230.0, 460.0), TWO_LINES),
        Content::Notice { title, text, .. } => {
            let room = ruler.width(Face::Small, text);
            let w = (70.0 + ruler.width(Face::Label, title).max(room)).clamp(230.0, 460.0);
            // All of it, as far as the window goes: this is where it's read.
            // Words don't break where a line ends, so a line holds a little less.
            let lines = (room * 1.08 / (w - 54.0)).ceil().clamp(1.0, NOTICE_LINES);
            (w, TWO_LINES + (lines - 1.0) * LINE)
        }
        Content::Context { label, .. } => (words(Face::Small, label, 44.0, 110.0, 300.0), TWO_LINES),
        Content::Chip { label, .. } => (words(Face::Label, label, 46.0, 130.0, 360.0), TWO_LINES),
        Content::Clipboard { .. } => (310.0, TWO_LINES),
        Content::Dashboard => PANE,
        Content::Now => (196.0, LOW),
        Content::Lyric { .. } | Content::Shelf { .. } | Content::Monitor => (small(content, ruler).map_or(200.0, |s| s.0), LOW),
        Content::Timer { .. } => (250.0, TWO_LINES),
        Content::Space { .. } => (small(content, ruler).map_or(200.0, |s| s.0), LOW),
        Content::Activity(a) => {
            let wide = 70.0 + ruler.width(Face::Label, &a.title).max(ruler.width(Face::Small, &a.detail)) + activity_value_room(a, ruler);
            let rows = TWO_LINES + if a.progress.is_some() { 12.0 } else { 0.0 } + if a.actions.is_empty() { 0.0 } else { 30.0 };
            (wide.max(110.0 + a.actions.len() as f32 * 98.0).clamp(300.0, 460.0), rows)
        }
        Content::Dots => (40.0, 16.0),
        Content::Awake { until } => (words(Face::Small, until, 38.0, 60.0, 190.0), 24.0),
        Content::Tour { text, .. } => (words(Face::Small, text, 62.0, 340.0, 460.0), 46.0),
    }
}

/// Room for the desktops' marks on the chip: a dot each, or past a handful,
/// "3/14" in figures.
pub(super) fn space_marks(n: usize) -> f32 {
    if n > SPACE_DOTS { 44.0 } else { n as f32 * 10.0 }
}

/// The most desktops shown as dots on the chip.
pub(super) const SPACE_DOTS: usize = 9;

/// Room for an activity's value on the right, at its widest ("12:34:56", "Needs you").
pub(super) fn activity_value_room(a: &crate::island::ActivityView, ruler: &Ruler) -> f32 {
    let words = if a.value.is_empty() { "00:00:00".to_string() } else { a.value.clone() };
    (ruler.width(Face::Mono, &words) + 12.0).clamp(40.0, 120.0)
}

/// Room for an adjuster's value ("25 min", "Two thirds · Bottom right").
pub(super) fn value_width(value: &str, ruler: &Ruler) -> f32 {
    (ruler.width(Face::Mono, value) + 6.0).clamp(44.0, 220.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_is_as_wide_as_its_words_not_as_its_letters() {
        let ruler = Ruler::default();
        let did = |label: &str| size(&Content::Did { icon: String::new(), label: label.into() }, false, &ruler).0;
        // The same number of letters, and not the same room.
        assert!(did("MMMMMMMMMMMMMMMMMMMMMMMM") > did("iiiiiiiiiiiiiiiiiiiiiiii") + 40.0);
    }

    #[test]
    fn nothing_is_counted_that_isnt_said() {
        let ruler = Ruler::default();
        let unset = |app: &str| size(&Content::Unavailable { label: "A rather long action name to fit in".into(), app: app.into() }, false, &ruler).0;
        assert!(unset("") < unset("x"), "\"isn't set here\" is shorter");
        let notice = |text: &str| size(&Content::Notice { icon: String::new(), title: "A rather long title for a notice here".into(), text: text.into() }, false, &ruler).0;
        assert_eq!(notice(""), ROOM + ruler.width(Face::Label, "A rather long title for a notice here"), "no ` · ` with nothing after it");
        assert_eq!(unavailable("Captions", ""), "Captions isn't set here");
        assert_eq!(joined("Build", ""), "Build");
        assert_eq!(joined("Build", "done"), "Build · done");
    }
}
