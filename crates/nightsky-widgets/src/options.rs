//! Every option a widget has: its name, what it may be, and what it is
//! until someone changes it. What a person changed is kept as a small map
//! ([`Own`]), for all widgets or for one; [`Look::of`] lays one's own over the
//! shared ones over the defaults.

use serde_json::{Map, Value, json};

use crate::clamp;
use crate::colour::{Rgb, unhex};

/// The options someone changed, by name.
pub type Own = Map<String, Value>;

/// What an option may be.
#[derive(Clone, Copy, Debug)]
pub enum May {
    Number(f32, f32),
    Yes,
    One(&'static [&'static str]),
    /// `#rrggbb`, or one of these words.
    Colour(&'static [&'static str]),
    /// Text, at most so many characters.
    Text(usize),
    Font,
    /// Nothing, or four corner sizes.
    Corners,
    /// Lines, each ticked or not.
    List,
    Date,
    Parts,
}

/// Which widgets an option is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    /// All at once, or one.
    Any,
    /// Only all at once.
    All,
    /// Only one.
    One,
}

pub struct Option_ {
    pub key: &'static str,
    pub of: Of,
    pub may: May,
}

const fn o(key: &'static str, of: Of, may: May) -> Option_ {
    Option_ { key, of, may }
}

pub const PARTS: [&str; 3] = ["CPU", "Memory", "Disk"];
/// The typefaces offered by name.
pub const FACES: [&str; 6] = ["Quiet", "Book", "Poster", "Technical", "Round", "Brush"];
/// The options that make a widget's background.
pub const PANEL: [&str; 18] = [
    "back", "strength", "blur", "fill", "fill2", "angle", "picture", "corner_size", "corners", "corner", "border", "border_width", "border_colour", "shadow", "shadow_soft", "shadow_far", "pad_x", "pad_y",
];
/// The options "Copy style" takes.
pub const STYLE: [&str; 26] = [
    "font", "weight", "spacing", "caps", "ink", "hot", "back", "strength", "blur", "fill", "fill2", "angle", "picture", "corner_size", "corners", "corner", "border", "border_width", "border_colour", "shadow", "shadow_soft", "shadow_far", "pad_x", "pad_y",
    "effect", "clear",
];

pub const OPTIONS: &[Option_] = &[
    o("font", Of::Any, May::Font),
    // 0: as the typeface has it.
    o("weight", Of::Any, May::Number(0.0, 900.0)),
    o("spacing", Of::Any, May::Number(-0.06, 0.3)),
    o("caps", Of::Any, May::Yes),
    o("align", Of::One, May::One(&["", "left", "centre", "right"])),
    o("ink", Of::Any, May::Colour(&["auto", "light", "dark"])),
    o("hot", Of::Any, May::Colour(&["auto", "text", "w0", "w1", "w2", "w3", "w4"])),
    o("clear", Of::Any, May::Number(0.0, 0.9)),
    o("effect", Of::Any, May::One(&["auto", "none", "shadow", "outline", "glow"])),
    o("tilt", Of::One, May::Number(-90.0, 90.0)),
    o("back", Of::Any, May::One(&["auto", "none", "shade", "glass", "solid", "two", "picture"])),
    o("strength", Of::Any, May::Number(0.0, 1.0)),
    o("blur", Of::Any, May::Number(0.0, 1.0)),
    o("fill", Of::Any, May::Colour(&["auto"])),
    o("fill2", Of::Any, May::Colour(&["auto"])),
    o("angle", Of::Any, May::Number(0.0, 360.0)),
    o("picture", Of::Any, May::Text(400)),
    o("corner_size", Of::Any, May::Number(0.0, 200.0)),
    o("corners", Of::Any, May::Corners),
    o("corner", Of::Any, May::One(&["round", "cut", "scoop"])),
    o("border", Of::Any, May::One(&["none", "line", "dash", "light", "corners", "side"])),
    o("border_width", Of::Any, May::Number(0.5, 12.0)),
    o("border_colour", Of::Any, May::Colour(&["auto", "hot"])),
    o("shadow", Of::Any, May::Number(0.0, 1.0)),
    o("shadow_soft", Of::Any, May::Number(0.0, 1.0)),
    o("shadow_far", Of::Any, May::Number(0.0, 1.0)),
    o("pad_x", Of::Any, May::Number(0.0, 4.0)),
    o("pad_y", Of::Any, May::Number(0.0, 4.0)),
    // A panel's own size.
    o("width", Of::One, May::Number(40.0, 4000.0)),
    o("height", Of::One, May::Number(30.0, 4000.0)),
    o("click", Of::One, May::One(&["own", "app", "web", "file", "music"])),
    o("to", Of::One, May::Text(400)),
    o("hover", Of::One, May::One(&["none", "fade", "only"])),
    o("when", Of::One, May::One(&["always", "music", "hours"])),
    o("from", Of::One, May::Number(0.0, 23.0)),
    o("until", Of::One, May::Number(0.0, 23.0)),
    o("through", Of::One, May::Yes),
    o("size", Of::All, May::Number(0.6, 1.8)),
    o("margin", Of::All, May::Number(24.0, 170.0)),
    o("gap", Of::All, May::Number(16.0, 110.0)),
    o("snap", Of::All, May::Yes),
    o("hours", Of::Any, May::One(&["auto", "12", "24"])),
    o("seconds", Of::Any, May::Yes),
    o("date", Of::Any, May::One(&["full", "month", "short", "numbers"])),
    o("degrees", Of::Any, May::One(&["c", "f"])),
    o("week", Of::Any, May::One(&["auto", "monday", "sunday"])),
    o("detail", Of::One, May::Number(0.5, 1.6)),
    o("lively", Of::One, May::Number(0.6, 1.35)),
    o("rows", Of::One, May::Number(1.0, 3.0)),
    o("list", Of::One, May::List),
    o("day_name", Of::One, May::Text(40)),
    o("day", Of::One, May::Date),
    o("note", Of::One, May::Text(400)),
    o("words", Of::One, May::Text(400)),
    o("parts", Of::One, May::Parts),
    o("city1", Of::One, May::Text(60)),
    o("city2", Of::One, May::Text(60)),
    o("city3", Of::One, May::Text(60)),
];

pub fn option(key: &str) -> Option<&'static Option_> {
    OPTIONS.iter().find(|o| o.key == key)
}

/// `year-month-day`, a day there is.
pub fn day(s: &str) -> Option<(u16, u16, u16)> {
    let mut p = s.split('-').map(|v| v.parse::<u16>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    (p.next().is_none() && (1900..=2200).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= crate::time::days_in(y, m)).then_some((y, m, d))
}

/// `v` as this option takes it: kept within its limits, or none where it
/// can't be made sense of.
pub fn sane(key: &str, v: &Value) -> Option<Value> {
    let cut = |s: &str, n: usize| s.chars().filter(|c| *c == '\n' || !c.is_control()).take(n).collect::<String>();
    Some(match option(key)?.may {
        May::Number(a, b) => {
            let n = v.as_f64()? as f32;
            let n = clamp(if n.is_finite() { n } else { return None }, a, b);
            // As a person would write it: no 0.30000001192.
            json!((f64::from(n) * 10_000.0).round() / 10_000.0)
        }
        May::Yes => json!(v.as_bool()?),
        May::One(of) => json!(of.iter().find(|w| Some(**w) == v.as_str())?),
        May::Colour(words) => {
            let s = v.as_str()?.trim().to_ascii_lowercase();
            if words.contains(&s.as_str()) { json!(s) } else { json!(crate::colour::hex(unhex(&s)?)) }
        }
        May::Text(n) => json!(cut(v.as_str()?, n)),
        May::Font => {
            let s = v.as_str()?;
            match s.strip_prefix("pc:") {
                Some(name) if !name.trim().is_empty() => json!(format!("pc:{}", cut(name.trim(), 60).replace('\n', ""))),
                _ => json!(FACES.iter().find(|f| **f == s)?),
            }
        }
        // Each corner alike, for one where all widgets have corners of their own.
        May::Corners if v.is_null() => Value::Null,
        May::Corners => {
            let l = v.as_array().filter(|l| l.len() == 4)?;
            Value::Array(l.iter().map(|c| c.as_f64().filter(|c| c.is_finite()).map(|c| json!(c.clamp(0.0, 200.0).round()))).collect::<Option<_>>()?)
        }
        May::List => {
            let one = |l: &Value| {
                let text = cut(l.get(0)?.as_str()?, 60).replace('\n', " ");
                (!text.trim().is_empty()).then(|| json!([text, l.get(1).is_some_and(|d| d.as_bool().unwrap_or(false))]))
            };
            Value::Array(v.as_array()?.iter().filter_map(one).take(12).collect())
        }
        May::Date => {
            let (y, m, d) = day(v.as_str()?)?;
            json!(format!("{y:04}-{m:02}-{d:02}"))
        }
        May::Parts => {
            let on: Vec<&str> = PARTS.into_iter().filter(|p| v.as_array().is_some_and(|l| l.iter().any(|x| x == p))).collect();
            if on.is_empty() { return None } else { json!(on) }
        }
    })
}

/// What an option is until it's changed. Those without one: what's kept
/// says whether there is one.
pub fn default(key: &str) -> Value {
    match key {
        "font" => json!("Quiet"),
        "weight" | "spacing" | "clear" | "tilt" => json!(0.0),
        "caps" | "seconds" | "through" => json!(false),
        "align" | "picture" | "to" => json!(""),
        "ink" | "hot" | "effect" | "hours" | "week" => json!("auto"),
        "width" => json!(520.0),
        "height" => json!(300.0),
        "click" => json!("own"),
        "hover" => json!("none"),
        "when" => json!("always"),
        "from" => json!(18.0),
        "until" => json!(23.0),
        "size" | "detail" | "lively" => json!(1.0),
        "margin" => json!(84.0),
        "gap" => json!(46.0),
        "snap" => json!(true),
        "date" => json!("full"),
        "degrees" => json!("c"),
        "rows" => json!(3.0),
        "list" => json!([["Drag me anywhere", true], ["Write your own list under Content", false]]),
        "day_name" => json!("New Year"),
        "note" => json!("Write a note\nunder Content."),
        "words" => json!("One thing\nat a time."),
        "parts" => json!(PARTS),
        "city1" => json!("London"),
        "city2" => json!("New York"),
        "city3" => json!("Tokyo"),
        "back" | "fill" | "fill2" | "border_colour" => json!("auto"),
        "strength" | "blur" => json!(0.5),
        "angle" => json!(135.0),
        "corner_size" => json!(18.0),
        "corner" => json!("round"),
        "border" => json!("none"),
        "border_width" => json!(1.5),
        "shadow" => json!(0.0),
        "shadow_soft" => json!(0.4),
        "shadow_far" => json!(0.3),
        "pad_x" => json!(1.1),
        "pad_y" => json!(0.9),
        _ => Value::Null,
    }
}

/// Drops what isn't an option for `of`, or can't be made sense of.
pub fn tidy(own: Own, one: bool) -> Own {
    let fits = |k: &str| option(k).is_some_and(|o| o.of == Of::Any || (o.of == Of::One) == one);
    own.into_iter().filter(|(k, _)| fits(k)).filter_map(|(k, v)| sane(&k, &v).map(|v| (k, v))).collect()
}

/// A colour someone may have left to Project Night Sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Auto,
    Light,
    Dark,
    /// The text's colour.
    Text,
    /// The highlight's.
    Hot,
    /// One of the wallpaper's strong colours.
    Of(usize),
    Own(Rgb),
}

impl Pick {
    fn of(s: &str) -> Self {
        match s {
            "light" => Self::Light,
            "dark" => Self::Dark,
            "text" => Self::Text,
            "hot" => Self::Hot,
            _ => match (unhex(s), s.strip_prefix('w').and_then(|n| n.parse().ok())) {
                (Some(c), _) => Self::Own(c),
                (_, Some(n)) => Self::Of(n),
                _ => Self::Auto,
            },
        }
    }

    pub fn own(self) -> Option<Rgb> {
        if let Self::Own(c) = self { Some(c) } else { None }
    }
}

macro_rules! words {
    ($(#[$m:meta])* $name:ident { $($(#[$a:meta])* $v:ident = $w:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($(#[$a])* $v),+ }
        impl $name {
            fn of(s: &str) -> Option<Self> { match s { $($w => Some(Self::$v),)+ _ => None } }
            /// As it's kept and told.
            pub fn word(self) -> &'static str { match self { $(Self::$v => $w),+ } }
        }
    };
}

words!(Back { Auto = "auto", None = "none", Shade = "shade", Glass = "glass", Solid = "solid", Two = "two", Picture = "picture" });
words!(Corner { Round = "round", Cut = "cut", Scoop = "scoop" });
words!(Border { None = "none", Line = "line", Dash = "dash", Light = "light", Corners = "corners", Side = "side" });
words!(Effect { Auto = "auto", None = "none", Shadow = "shadow", Outline = "outline", Glow = "glow" });
words!(Click { Own = "own", App = "app", Web = "web", File = "file", Music = "music" });
words!(Hover { None = "none", Fade = "fade", Only = "only" });
words!(When { Always = "always", Music = "music", Hours = "hours" });
words!(DateAs { Full = "full", Month = "month", Short = "short", Numbers = "numbers" });
words!(#[derive(Default, serde::Serialize, serde::Deserialize)] #[serde(rename_all = "snake_case")] Align { #[default] Left = "left", Centre = "centre", Right = "right" });

/// Every option as it stands for one widget.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub font: String,
    pub weight: f32,
    pub spacing: f32,
    pub caps: bool,
    /// None: from where it stands.
    pub align: Option<Align>,
    pub ink: Pick,
    pub hot: Pick,
    /// How see-through the whole widget is.
    pub clear: f32,
    pub effect: Effect,
    pub tilt: f32,
    pub back: Back,
    pub strength: f32,
    pub blur: f32,
    pub fill: Pick,
    pub fill2: Pick,
    pub angle: f32,
    pub picture: String,
    pub corner_size: f32,
    pub corners: Option<[f32; 4]>,
    pub corner: Corner,
    pub border: Border,
    pub border_width: f32,
    pub border_colour: Pick,
    pub shadow: f32,
    pub shadow_soft: f32,
    pub shadow_far: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub width: f32,
    pub height: f32,
    pub click: Click,
    pub to: String,
    pub hover: Hover,
    pub when: When,
    pub from: u16,
    pub until: u16,
    pub through: bool,
    /// None: as Windows has it.
    pub h12: Option<bool>,
    pub seconds: bool,
    pub date: DateAs,
    pub fahrenheit: bool,
    pub monday: Option<bool>,
    pub detail: f32,
    pub lively: f32,
    pub rows: usize,
    pub list: Vec<(String, bool)>,
    pub day_name: String,
    /// None: the next new year.
    pub day: Option<(u16, u16, u16)>,
    pub note: String,
    pub words: String,
    pub parts: Vec<String>,
    pub cities: [String; 3],
}

impl Look {
    /// A widget's options: its own, else the shared ones, else the defaults.
    /// `panel`: it's the panel widget, which is glass of its own accord.
    pub fn of(shared: &Own, own: &Own, panel: bool) -> Self {
        let get = |k: &str| own.get(k).or_else(|| shared.get(k));
        let n = |k: &str, d: f32| get(k).and_then(Value::as_f64).map_or(d, |v| v as f32);
        let s = |k: &str| get(k).and_then(Value::as_str).unwrap_or_default();
        let yes = |k: &str| get(k).and_then(Value::as_bool).unwrap_or(false);
        let or = |k: &str, d: &str| get(k).and_then(Value::as_str).unwrap_or(d).to_string();
        let list = || get("list").and_then(Value::as_array).map(|l| l.iter().filter_map(|x| Some((x.get(0)?.as_str()?.to_string(), x.get(1)?.as_bool()?))).collect());
        let back = Back::of(s("back")).unwrap_or(Back::Auto);
        Self {
            font: or("font", "Quiet"),
            weight: n("weight", 0.0),
            spacing: n("spacing", 0.0),
            caps: yes("caps"),
            align: Align::of(s("align")),
            ink: Pick::of(s("ink")),
            hot: Pick::of(s("hot")),
            clear: n("clear", 0.0),
            effect: Effect::of(s("effect")).unwrap_or(Effect::Auto),
            tilt: n("tilt", 0.0),
            back: if panel && back == Back::Auto { Back::Glass } else { back },
            strength: n("strength", 0.5),
            blur: n("blur", 0.5),
            fill: Pick::of(s("fill")),
            fill2: Pick::of(s("fill2")),
            angle: n("angle", 135.0),
            picture: s("picture").into(),
            corner_size: n("corner_size", 18.0),
            corners: get("corners").and_then(Value::as_array).filter(|l| l.len() == 4).map(|l| [0, 1, 2, 3].map(|i| l[i].as_f64().unwrap_or(0.0) as f32)),
            corner: Corner::of(s("corner")).unwrap_or(Corner::Round),
            border: Border::of(s("border")).unwrap_or(Border::None),
            border_width: n("border_width", 1.5),
            border_colour: Pick::of(s("border_colour")),
            shadow: n("shadow", 0.0),
            shadow_soft: n("shadow_soft", 0.4),
            shadow_far: n("shadow_far", 0.3),
            pad_x: if panel { 0.0 } else { n("pad_x", 1.1) },
            pad_y: if panel { 0.0 } else { n("pad_y", 0.9) },
            width: n("width", 520.0),
            height: n("height", 300.0),
            click: Click::of(s("click")).unwrap_or(Click::Own),
            to: s("to").into(),
            hover: Hover::of(s("hover")).unwrap_or(Hover::None),
            when: When::of(s("when")).unwrap_or(When::Always),
            from: n("from", 18.0) as u16,
            until: n("until", 23.0) as u16,
            through: yes("through"),
            h12: match s("hours") {
                "12" => Some(true),
                "24" => Some(false),
                _ => None,
            },
            seconds: yes("seconds"),
            date: DateAs::of(s("date")).unwrap_or(DateAs::Full),
            fahrenheit: s("degrees") == "f",
            monday: match s("week") {
                "monday" => Some(true),
                "sunday" => Some(false),
                _ => None,
            },
            detail: n("detail", 1.0),
            lively: n("lively", 1.0),
            rows: n("rows", 3.0).round() as usize,
            list: list().unwrap_or_else(|| vec![("Drag me anywhere".into(), true), ("Write your own list under Content".into(), false)]),
            day_name: or("day_name", "New Year"),
            day: day(s("day")),
            note: or("note", "Write a note\nunder Content."),
            words: or("words", "One thing\nat a time."),
            parts: get("parts").and_then(Value::as_array).map_or_else(|| PARTS.map(String::from).to_vec(), |l| l.iter().filter_map(|p| p.as_str().map(String::from)).collect()),
            cities: [or("city1", "London"), or("city2", "New York"), or("city3", "Tokyo")],
        }
    }

    /// It has a background of its own, which text is read against.
    pub fn filled(&self) -> bool {
        matches!(self.back, Back::Solid | Back::Two | Back::Glass | Back::Picture)
    }

    /// It has an outline to draw: a background, or a border.
    pub fn boxed(&self) -> bool {
        self.filled() || self.border != Border::None
    }

    /// Whether it shows now: `hour` of the day, `music` playing.
    pub fn shows(&self, hour: u16, music: bool) -> bool {
        match self.when {
            When::Always => true,
            When::Music => music,
            When::Hours if self.from <= self.until => (self.from..self.until).contains(&hour),
            When::Hours => hour >= self.from || hour < self.until,
        }
    }
}

/// How all widgets are set out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shared {
    pub size: f32,
    pub margin: f32,
    pub gap: f32,
    pub snap: bool,
}

impl Shared {
    pub fn of(own: &Own) -> Self {
        let n = |k: &str, d: f32| own.get(k).and_then(Value::as_f64).map_or(d, |v| v as f32);
        Self { size: n("size", 1.0), margin: n("margin", 84.0), gap: n("gap", 46.0), snap: own.get("snap").and_then(Value::as_bool).unwrap_or(true) }
    }
}

/// The ready-made backgrounds.
pub const PRESETS: [&str; 12] = ["Automatic", "Clear glass", "Frosted glass", "Dark glass", "White glass", "Solid", "Two colours", "Paper", "Cut corners", "Outline", "Brackets", "Side line"];

pub fn preset(name: &str) -> Option<Own> {
    let v = match name {
        "Automatic" => json!({}),
        "Clear glass" => json!({"back":"glass","blur":0.15,"strength":0.15,"border":"light","corner_size":26,"shadow":0.25}),
        "Frosted glass" => json!({"back":"glass","blur":0.6,"strength":0.28,"border":"light","corner_size":26,"shadow":0.3}),
        "Dark glass" => json!({"back":"glass","blur":0.6,"strength":0.7,"fill":"#0e0c14","border":"light","border_width":1,"corner_size":26,"shadow":0.35}),
        "White glass" => json!({"back":"glass","blur":0.6,"strength":0.6,"fill":"#ffffff","border":"light","corner_size":26,"shadow":0.2}),
        "Solid" => json!({"back":"solid","strength":0.95,"corner_size":14,"shadow":0.3}),
        "Two colours" => json!({"back":"two","strength":0.85,"corner_size":22,"shadow":0.2}),
        "Paper" => json!({"back":"solid","fill":"#f4efe3","strength":1,"corner_size":4,"shadow":0.4}),
        "Cut corners" => json!({"back":"glass","blur":0.4,"strength":0.5,"corner":"cut","corners":[26,0,26,0],"border":"line","border_colour":"hot"}),
        "Outline" => json!({"back":"none","border":"line","corner_size":18}),
        "Brackets" => json!({"back":"none","border":"corners","border_width":2.5,"border_colour":"hot","corner_size":0}),
        "Side line" => json!({"back":"none","border":"side","border_width":4,"border_colour":"hot","corner_size":0,"pad_x":0.9,"pad_y":0.3}),
        _ => return None,
    };
    v.as_object().cloned().map(|o| tidy(o, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_known_once_and_styles_are_options() {
        for (i, a) in OPTIONS.iter().enumerate() {
            assert!(OPTIONS[i + 1..].iter().all(|b| a.key != b.key), "{} twice", a.key);
        }
        for k in PANEL.iter().chain(&STYLE) {
            assert_eq!(option(k).map(|o| o.of), Some(Of::Any), "{k}");
        }
    }

    #[test]
    fn values_are_kept_within_limits_or_dropped() {
        assert_eq!(sane("clear", &json!(7)), Some(json!(0.9)));
        assert_eq!(sane("ink", &json!("#FFF")), Some(json!("#ffffff")));
        assert_eq!(sane("day", &json!("2027-2-9")), Some(json!("2027-02-09")));
        assert_eq!(sane("parts", &json!(["Disk", "CPU", "Toast"])), Some(json!(["CPU", "Disk"])));
        assert_eq!(sane("corners", &json!([1, 2.4, 900, 0])), Some(json!([1.0, 2.0, 200.0, 0.0])));
        assert_eq!(sane("list", &json!([["Milk", true], ["", false], ["Bread"]])), Some(json!([["Milk", true], ["Bread", false]])));
        for (k, v) in [("ink", json!("mauve")), ("font", json!("Comic")), ("font", json!("pc: ")), ("day", json!("2027-02-30")), ("parts", json!([])), ("corners", json!([1, 2])), ("toaster", json!(1)), ("tilt", json!("5"))] {
            assert_eq!(sane(k, &v), None, "{k} {v}");
        }
    }

    #[test]
    fn ones_own_over_the_shared_over_the_defaults() {
        let shared = json!({"tilt": 4, "weight": 700, "caps": true, "size": 1.2}).as_object().cloned().unwrap();
        let own = json!({"weight": 300, "size": 1.7, "back": "nonsense"}).as_object().cloned().unwrap();
        let look = Look::of(&tidy(shared.clone(), false), &tidy(own, true), false);
        assert_eq!((look.weight, look.caps, look.tilt, look.back), (300.0, true, 0.0, Back::Auto), "a tilt is one widget's own");
        assert_eq!(Shared::of(&tidy(shared, false)).size, 1.2);
        assert_eq!(Look::of(&Own::new(), &Own::new(), true).back, Back::Glass, "a panel is glass until told otherwise");
    }

    #[test]
    fn what_is_told_of_an_option_unchanged_is_what_it_is() {
        let none = Look::of(&Own::new(), &Own::new(), false);
        for o in OPTIONS {
            let v = default(o.key);
            assert_eq!(v.is_null(), matches!(o.key, "corners" | "day"), "{}", o.key);
            if !v.is_null() {
                assert_eq!(sane(o.key, &v), Some(v.clone()), "{}", o.key);
                let one: Own = [(o.key.to_string(), v)].into_iter().collect();
                assert_eq!(Look::of(&Own::new(), &one, false), none, "{}", o.key);
                assert_eq!(Shared::of(&one), Shared::of(&Own::new()), "{}", o.key);
            }
        }
    }

    #[test]
    fn set_hours_run_over_midnight() {
        let at = |from: u16, until: u16, h| Look { when: When::Hours, from, until, ..Look::of(&Own::new(), &Own::new(), false) }.shows(h, false);
        assert!(at(18, 23, 18) && !at(18, 23, 23) && at(22, 6, 2) && at(22, 6, 23) && !at(22, 6, 12) && !at(9, 9, 9));
    }

    #[test]
    fn ready_made_backgrounds_are_options_and_only_of_the_background() {
        for name in PRESETS {
            let p = preset(name).unwrap();
            assert_eq!(tidy(p.clone(), false).len(), p.len(), "{name}");
            assert!(p.keys().all(|k| PANEL.contains(&k.as_str())), "{name}");
        }
    }
}
