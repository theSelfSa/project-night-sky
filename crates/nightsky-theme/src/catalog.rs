//! Every value a theme can set. A token's default is what a theme gets when
//! neither it nor anything it extends says otherwise; `"@name"` follows another
//! token, which is how new surfaces inherit from what themes already define.

/// What a surface is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[derive(Default)]
pub enum Material {
    /// The screen shows through, blurred: as clear glass.
    Glass,
    /// The same as frosted glass: `see-through` says how much shows.
    #[default]
    Frost,
    /// No blur: the tint alone, opaque.
    Solid,
    /// No blur and pure black behind it.
    Amoled,
}

impl Material {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "glass" => Self::Glass,
            "frost" => Self::Frost,
            "solid" => Self::Solid,
            "amoled" => Self::Amoled,
            _ => return None,
        })
    }

    /// Windows blurs the screen behind it.
    pub fn blurred(self) -> bool {
        matches!(self, Self::Glass | Self::Frost)
    }
}

/// The island's body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[derive(Default)]
pub enum Form {
    /// A machined plate bolted to the top of the screen.
    #[default]
    Clamp,
    /// A visor floating under the top of the screen, its doors sliding open.
    Shutter,
    /// A starship console: a rounded frame of flat colour blocks round a black screen.
    Elbow,
    /// Mobile armour bolted to the top of the screen, with a chin, panel lines and a sensor.
    Vee,
}

impl Form {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "clamp" => Self::Clamp,
            "shutter" => Self::Shutter,
            "elbow" => Self::Elbow,
            "vee" => Self::Vee,
            _ => return None,
        })
    }
}

/// How Alt+Tab shows your windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[derive(Default)]
pub enum SwitchStyle {
    /// A tilted stack in a rack, in the manner of Flip 3D.
    #[default]
    Magazine,
    /// Hangar bays rising one behind another.
    Bulkhead,
    /// Windows round you on a drum the dial turns.
    Drum,
    /// A pile of manga pages, the chosen one pulled out.
    Ink,
    /// A flat rail, which needs no graphics card.
    Rail,
    /// Windows on an arc round a reactor's turning rings.
    Reactor,
    /// A red slash with tail-lights streaming past.
    Rider,
    /// Windows hanging in falling code, going deeper.
    Dive,
    /// A hexagon alert running out from the stack.
    Sortie,
    /// Bare windows receding to the left; the front one slides off to the right.
    Cascade,
    /// Bare windows receding to the right; the front one lifts away.
    Riffle,
    /// Bare windows fanned out like a hand of cards.
    Fan,
    /// Bare windows straight back into the distance; the front one passes you.
    Tunnel,
    /// Flip 3D as Windows Vista had it: the live windows turned on their
    /// sides, stacked one behind the other up and away; the front one drops
    /// out and goes round to the back.
    Flip,
    /// Every window at once, in rows, each flying there from where it is.
    Spread,
}

impl SwitchStyle {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "magazine" => Self::Magazine,
            "bulkhead" => Self::Bulkhead,
            "drum" => Self::Drum,
            "ink" => Self::Ink,
            "rail" => Self::Rail,
            "reactor" => Self::Reactor,
            "rider" => Self::Rider,
            "dive" => Self::Dive,
            "sortie" => Self::Sortie,
            "cascade" => Self::Cascade,
            "riffle" => Self::Riffle,
            "fan" => Self::Fan,
            "tunnel" => Self::Tunnel,
            "flip" => Self::Flip,
            "spread" => Self::Spread,
            _ => return None,
        })
    }
}

/// How the Start sheet is drawn. Every style shows the same things and takes
/// the same controls; only the composition, materials, type and entrance change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StartStyle {
    /// Flight Deck: operator stations in a tier under one big main screen.
    #[default]
    Deck,
    /// A technical drawing: a frame, numbered callouts and spec tables.
    Schematic,
    /// Armour Bay: the wheel's own plates in hangar bays, with stencilled numbers.
    Armour,
    /// Three systems that vote, under huge title-card type.
    Tribunal,
    /// A city at night: tall neon signs and tail-light trails.
    Skyline,
    /// Diving into the net: a floor of light, falling code, windows at depth.
    Dive,
    /// Sensor rings round the search, the outer ones running off the edges.
    Orbit,
    /// A cockpit display, with brackets on the windows behind it.
    Visor,
    /// A wall of hexagons, with an alert running through them.
    Hive,
    /// Phosphor screens and stacked windows of text.
    Console,
    /// Folding Screen: six painted leaves.
    Folding,
}

impl StartStyle {
    /// Every style, in the order they are built and offered.
    pub const ALL: [Self; 11] =
        [Self::Deck, Self::Schematic, Self::Armour, Self::Tribunal, Self::Skyline, Self::Dive, Self::Orbit, Self::Visor, Self::Hive, Self::Console, Self::Folding];

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "deck" => Self::Deck,
            "schematic" => Self::Schematic,
            "armour" => Self::Armour,
            "tribunal" => Self::Tribunal,
            "skyline" => Self::Skyline,
            "dive" => Self::Dive,
            "orbit" => Self::Orbit,
            "visor" => Self::Visor,
            "hive" => Self::Hive,
            "console" => Self::Console,
            "folding" => Self::Folding,
            _ => return None,
        })
    }

    /// As a theme writes it.
    pub fn id(self) -> &'static str {
        match self {
            Self::Deck => "deck",
            Self::Schematic => "schematic",
            Self::Armour => "armour",
            Self::Tribunal => "tribunal",
            Self::Skyline => "skyline",
            Self::Dive => "dive",
            Self::Orbit => "orbit",
            Self::Visor => "visor",
            Self::Hive => "hive",
            Self::Console => "console",
            Self::Folding => "folding",
        }
    }

    /// As people read it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Deck => "Flight Deck",
            Self::Schematic => "Schematic",
            Self::Armour => "Armour Bay",
            Self::Tribunal => "Tribunal",
            Self::Skyline => "Skyline",
            Self::Dive => "Dive",
            Self::Orbit => "Orbit",
            Self::Visor => "Visor",
            Self::Hive => "Hive",
            Self::Console => "Console",
            Self::Folding => "Folding Screen",
        }
    }
}

/// The mouse pointer's design, any with any theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerStyle {
    /// A stroke of a loaded brush, with a red seal; an ensō while busy.
    Brush,
    /// A chiselled dart with one red tick.
    #[default]
    Blade,
    /// Only the wireframe, in phosphor, with the screen showing through.
    Wire,
    /// Thrown forward, its second colour slipping off behind it.
    Neon,
    /// Red plate and gold edges round a lit reactor.
    Armour,
    /// A chamfered slab with a green edge and a warning band.
    Launch,
    /// Flat rounded colour blocks with open gaps.
    Console,
    /// A crest of white armour, a chest block and a gold fin.
    Fin,
}

impl PointerStyle {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "brush" => Self::Brush,
            "blade" => Self::Blade,
            "wire" => Self::Wire,
            "neon" => Self::Neon,
            "armour" => Self::Armour,
            "launch" => Self::Launch,
            "console" => Self::Console,
            "fin" => Self::Fin,
            _ => return None,
        })
    }
}

/// How a theme's parts move.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Motion {
    /// Stiff, with one hard bounce, and some parts held in steps as cel animation was.
    #[default]
    Snap,
    /// Big armour: it takes its time and lands hard.
    Heavy,
    /// Smooth and level, with no held steps and no bounce: a console's lights.
    Glide,
    /// Quick and light.
    Quick,
}

impl Motion {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "snap" => Self::Snap,
            "heavy" => Self::Heavy,
            "glide" => Self::Glide,
            "quick" => Self::Quick,
            _ => return None,
        })
    }
}

/// Weather over the wheel while it's open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Atmosphere {
    #[default]
    None,
    /// Slanted streaks falling past.
    Rain,
    /// Fine specks drifting sideways.
    Dust,
    /// Grey flakes falling slowly.
    Ash,
    /// Sparks rising.
    Embers,
    /// Small leaves turning as they drift down.
    Leaves,
}

impl Atmosphere {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "none" => Self::None,
            "rain" => Self::Rain,
            "dust" => Self::Dust,
            "ash" => Self::Ash,
            "embers" => Self::Embers,
            "leaves" => Self::Leaves,
            _ => return None,
        })
    }
}

/// The ornament round the wheel's screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Centre {
    #[default]
    Plain,
    /// Fine rings and ticks, like an eye's iris under a lens.
    Iris,
    /// A bright ring of light, brighter on one side, round the dark.
    Accretion,
    /// Concentric bands in the theme's marking colours.
    Shield,
    /// A soft glowing ring.
    Halo,
    /// Arms spiralling out.
    Spiral,
    /// A segmented lens that scans round.
    Lens,
}

impl Centre {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "plain" => Self::Plain,
            "iris" => Self::Iris,
            "accretion" => Self::Accretion,
            "shield" => Self::Shield,
            "halo" => Self::Halo,
            "spiral" => Self::Spiral,
            "lens" => Self::Lens,
            _ => return None,
        })
    }
}

/// How the chosen thing's name changes on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Digits {
    /// A wipe across.
    #[default]
    Plain,
    /// Characters roll through like glowing tubes before they settle.
    Nixie,
    /// Typed out a letter at a time, behind a block cursor.
    Type,
    /// Each letter drops into its place, one after another.
    Sort,
    /// Written in from left to right, the pen's edge in the signal colour.
    Ink,
}

impl Digits {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "plain" => Self::Plain,
            "nixie" => Self::Nixie,
            "type" => Self::Type,
            "sort" => Self::Sort,
            "ink" => Self::Ink,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Color,
    Number,
    Flag,
    Font,
    Material,
    Form,
    Switch,
    Start,
    Menu,
    Pointer,
    Motion,
    Atmosphere,
    Centre,
    Digits,
    Palette,
    WallTransition,
    WallPicker,
    WidgetFrame,
    ClockStyle,
    Layout,
}

/// One value a theme can set.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    /// As Rust names it; [`Spec::name`] is how themes write it.
    pub field: &'static str,
    pub group: &'static str,
    pub kind: Kind,
    pub default: &'static str,
    pub label: &'static str,
}

impl Spec {
    /// `plate-shade`, as a `theme.json` writes it.
    pub fn name(&self) -> String {
        self.field.replace('_', "-")
    }
}

macro_rules! rust_type {
    (Color) => { u32 };
    (Number) => { f32 };
    (Flag) => { bool };
    (Font) => { String };
    (Material) => { Material };
    (Form) => { Form };
    (Switch) => { SwitchStyle };
    (Start) => { StartStyle };
    (Menu) => { crate::wall::MenuForm };
    (Pointer) => { PointerStyle };
    (Motion) => { Motion };
    (Atmosphere) => { Atmosphere };
    (Centre) => { Centre };
    (Digits) => { Digits };
    (Palette) => { Vec<u32> };
    (WallTransition) => { crate::wall::WallTransition };
    (WallPicker) => { crate::wall::WallPicker };
    (WidgetFrame) => { crate::desk::WidgetFrame };
    (ClockStyle) => { crate::desk::ClockStyle };
    (Layout) => { String };
}

macro_rules! parse_value {
    (Color, $raw:expr) => { crate::colour::parse_hex($raw).ok_or_else(|| format!("\"{}\" isn't a colour like #rrggbb", $raw)) };
    (Number, $raw:expr) => { $raw.parse::<f32>().ok().filter(|n| n.is_finite()).ok_or_else(|| format!("\"{}\" isn't a number", $raw)) };
    (Flag, $raw:expr) => { match $raw { "true" => Ok(true), "false" => Ok(false), other => Err(format!("\"{other}\" isn't true or false")) } };
    (Font, $raw:expr) => { if $raw.is_empty() { Err("a font needs a name".to_string()) } else { Ok($raw.to_string()) } };
    (Material, $raw:expr) => { Material::parse($raw).ok_or_else(|| format!("\"{}\" isn't glass, frost, solid or amoled", $raw)) };
    (Form, $raw:expr) => { Form::parse($raw).ok_or_else(|| format!("\"{}\" isn't clamp, shutter, elbow or vee", $raw)) };
    (Switch, $raw:expr) => { SwitchStyle::parse($raw).ok_or_else(|| format!("\"{}\" isn't spread, flip, cascade, riffle, fan, tunnel, magazine, bulkhead, drum, ink, rail, reactor, rider, dive or sortie", $raw)) };
    (Start, $raw:expr) => { StartStyle::parse($raw).ok_or_else(|| format!("\"{}\" isn't deck, schematic, armour, tribunal, skyline, dive, orbit, visor, hive, console or folding", $raw)) };
    (Menu, $raw:expr) => { crate::wall::MenuForm::parse($raw).ok_or_else(|| format!("\"{}\" isn't a menu form: {}", $raw, crate::wall::MenuForm::ids())) };
    (Pointer, $raw:expr) => { PointerStyle::parse($raw).ok_or_else(|| format!("\"{}\" isn't brush, blade, wire, neon, armour, launch, console or fin", $raw)) };
    (Motion, $raw:expr) => { Motion::parse($raw).ok_or_else(|| format!("\"{}\" isn't snap, heavy, glide or quick", $raw)) };
    (Atmosphere, $raw:expr) => { Atmosphere::parse($raw).ok_or_else(|| format!("\"{}\" isn't none, rain, dust, ash, embers or leaves", $raw)) };
    (Centre, $raw:expr) => { Centre::parse($raw).ok_or_else(|| format!("\"{}\" isn't plain, iris, accretion, shield, halo, spiral or lens", $raw)) };
    (Digits, $raw:expr) => { Digits::parse($raw).ok_or_else(|| format!("\"{}\" isn't plain, nixie, type, sort or ink", $raw)) };
    (Palette, $raw:expr) => { parse_palette($raw) };
    (WallTransition, $raw:expr) => { crate::wall::WallTransition::parse($raw).ok_or_else(|| format!("\"{}\" isn't a wallpaper transition: {}", $raw, crate::wall::WallTransition::ids())) };
    (WallPicker, $raw:expr) => { crate::wall::WallPicker::parse($raw).ok_or_else(|| format!("\"{}\" isn't a wallpaper picker: {}", $raw, crate::wall::WallPicker::ids())) };
    (WidgetFrame, $raw:expr) => { crate::desk::WidgetFrame::parse($raw).ok_or_else(|| format!("\"{}\" isn't none, glass, plate, hud or paper", $raw)) };
    (ClockStyle, $raw:expr) => { crate::desk::ClockStyle::parse($raw).ok_or_else(|| format!("\"{}\" isn't classic, bold, poster, stack, script or tech", $raw)) };
    (Layout, $raw:expr) => { crate::desk::parse_layout($raw).map(|_| $raw.to_string()) };
}

/// Colours like `#rrggbb`, with spaces or commas between. None at all is fine.
fn parse_palette(raw: &str) -> Result<Vec<u32>, String> {
    raw.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| crate::colour::parse_hex(part).ok_or_else(|| format!("\"{part}\" isn't a colour like #rrggbb")))
        .collect()
}

macro_rules! catalog {
    ($($group:literal { $($field:ident: $kind:ident = $default:literal, $label:literal;)* })*) => {
        /// A theme with every value resolved: what surfaces draw from.
        #[derive(Clone, Debug, PartialEq)]
        pub struct Theme {
            pub id: String,
            pub name: String,
            /// The key colour follows this, when it does.
            pub accent_from: Option<crate::pack::AccentSource>,
            /// Every colour follows it, not only the accent (`palette.rs`).
            pub accent_all: bool,
            /// What glass does to what's behind it; none: all of it is solid
            /// (`glass.rs`).
            pub glass: Option<crate::glass::Pane>,
            /// The signal before glass had it lighter, if it did: [`Theme::stamp`].
            pub own_signal: Option<u32>,
            $($(pub $field: rust_type!($kind),)*)*
        }

        /// Every value a theme can set.
        pub const TOKENS: &[Spec] = &[
            $($(Spec { field: stringify!($field), group: $group, kind: Kind::$kind, default: $default, label: $label },)*)*
        ];

        impl Theme {
            /// Sets one value from its text.
            pub(crate) fn set(&mut self, field: &str, raw: &str) -> Result<(), String> {
                match field {
                    $($(stringify!($field) => self.$field = parse_value!($kind, raw)?,)*)*
                    other => return Err(format!("{other} isn't a theme value")),
                }
                Ok(())
            }

            /// Checks a value's text without keeping it.
            pub(crate) fn check(field: &str, raw: &str) -> Result<(), String> {
                match field {
                    $($(stringify!($field) => parse_value!($kind, raw).map(|_| ()),)*)*
                    other => Err(format!("{other} isn't a theme value")),
                }
            }

            /// Every value at nothing, ready to be filled.
            pub(crate) fn blank() -> Self {
                Self {
                    id: String::new(),
                    name: String::new(),
                    accent_from: None,
                    accent_all: false,
                    glass: None,
                    own_signal: None,
                    $($($field: Default::default(),)*)*
                }
            }

            /// `(token name, value as text)` for each value, for pages that use them.
            pub fn values(&self) -> Vec<(String, String)> {
                let mut out = Vec::with_capacity(TOKENS.len());
                $($(out.push((stringify!($field).replace('_', "-"), Shown::shown(&self.$field)));)*)*
                out
            }

            /// Every colour in it, by field, to change in place.
            pub(crate) fn each_colour(&mut self, mut f: impl FnMut(&'static str, &mut u32)) {
                $($(Blend::colours(&mut self.$field, &mut |c| f(stringify!($field), c));)*)*
            }

            /// `to` on its way from `from`: colours and amounts in between at
            /// `by` (0 to 1), everything that can't be halfway already there.
            pub fn between(from: &Self, to: &Self, by: f32) -> Self {
                let mut t = to.clone();
                $($(Blend::blend(&mut t.$field, &from.$field, 1.0 - by);)*)*
                t
            }

            /// Takes one value from another theme.
            pub(crate) fn take(&mut self, field: &str, from: &Self) {
                match field {
                    $($(stringify!($field) => self.$field = from.$field.clone(),)*)*
                    _ => {}
                }
            }
        }
    };
}

/// What of a value can be halfway between two themes, and which are colours.
trait Blend: Sized {
    fn colours(&mut self, _: &mut dyn FnMut(&mut u32)) {}
    /// Moved `by` (0 to 1) toward `other`.
    fn blend(&mut self, _other: &Self, _by: f32) {}
}
impl Blend for u32 {
    fn colours(&mut self, f: &mut dyn FnMut(&mut u32)) {
        f(self);
    }
    fn blend(&mut self, other: &Self, by: f32) {
        *self = crate::colour::mix(*self, *other, by);
    }
}
impl Blend for f32 {
    fn blend(&mut self, other: &Self, by: f32) {
        *self += (other - *self) * by;
    }
}
impl Blend for Vec<u32> {
    fn colours(&mut self, f: &mut dyn FnMut(&mut u32)) {
        self.iter_mut().for_each(f);
    }
}
macro_rules! whole {
    ($($t:ty),*) => { $(impl Blend for $t {})* };
}
whole!(bool, String, Material, Form, SwitchStyle, StartStyle, PointerStyle, Motion, Atmosphere, Centre, Digits, crate::wall::WallTransition, crate::wall::WallPicker, crate::wall::MenuForm, crate::desk::WidgetFrame, crate::desk::ClockStyle);

trait Shown {
    fn shown(&self) -> String;
}
impl Shown for u32 {
    fn shown(&self) -> String {
        crate::colour::hex(*self)
    }
}
impl Shown for f32 {
    fn shown(&self) -> String {
        self.to_string()
    }
}
impl Shown for bool {
    fn shown(&self) -> String {
        self.to_string()
    }
}
impl Shown for Vec<u32> {
    fn shown(&self) -> String {
        self.iter().map(|c| crate::colour::hex(*c)).collect::<Vec<_>>().join(" ")
    }
}
impl Shown for String {
    fn shown(&self) -> String {
        self.clone()
    }
}
impl Shown for Material {
    fn shown(&self) -> String {
        match self {
            Self::Glass => "glass",
            Self::Frost => "frost",
            Self::Solid => "solid",
            Self::Amoled => "amoled",
        }
        .to_string()
    }
}

impl Shown for Form {
    fn shown(&self) -> String {
        match self {
            Self::Clamp => "clamp",
            Self::Shutter => "shutter",
            Self::Elbow => "elbow",
            Self::Vee => "vee",
        }
        .to_string()
    }
}

impl Shown for SwitchStyle {
    fn shown(&self) -> String {
        match self {
            Self::Magazine => "magazine",
            Self::Bulkhead => "bulkhead",
            Self::Drum => "drum",
            Self::Ink => "ink",
            Self::Rail => "rail",
            Self::Reactor => "reactor",
            Self::Rider => "rider",
            Self::Dive => "dive",
            Self::Sortie => "sortie",
            Self::Cascade => "cascade",
            Self::Riffle => "riffle",
            Self::Fan => "fan",
            Self::Tunnel => "tunnel",
            Self::Flip => "flip",
            Self::Spread => "spread",
        }
        .to_string()
    }
}

impl Shown for crate::wall::WallTransition {
    fn shown(&self) -> String {
        self.id().to_string()
    }
}

impl Shown for crate::wall::WallPicker {
    fn shown(&self) -> String {
        self.id().to_string()
    }
}

impl Shown for crate::wall::MenuForm {
    fn shown(&self) -> String {
        self.id().to_string()
    }
}

impl Shown for StartStyle {
    fn shown(&self) -> String {
        self.id().to_string()
    }
}

impl Shown for PointerStyle {
    fn shown(&self) -> String {
        match self {
            Self::Brush => "brush",
            Self::Blade => "blade",
            Self::Wire => "wire",
            Self::Neon => "neon",
            Self::Armour => "armour",
            Self::Launch => "launch",
            Self::Console => "console",
            Self::Fin => "fin",
        }
        .to_string()
    }
}

impl Shown for Atmosphere {
    fn shown(&self) -> String {
        match self {
            Self::None => "none",
            Self::Rain => "rain",
            Self::Dust => "dust",
            Self::Ash => "ash",
            Self::Embers => "embers",
            Self::Leaves => "leaves",
        }
        .to_string()
    }
}

impl Shown for Centre {
    fn shown(&self) -> String {
        match self {
            Self::Plain => "plain",
            Self::Iris => "iris",
            Self::Accretion => "accretion",
            Self::Shield => "shield",
            Self::Halo => "halo",
            Self::Spiral => "spiral",
            Self::Lens => "lens",
        }
        .to_string()
    }
}

impl Shown for Digits {
    fn shown(&self) -> String {
        match self {
            Self::Plain => "plain",
            Self::Nixie => "nixie",
            Self::Type => "type",
            Self::Sort => "sort",
            Self::Ink => "ink",
        }
        .to_string()
    }
}

impl Shown for crate::desk::WidgetFrame {
    fn shown(&self) -> String {
        self.id().to_string()
    }
}

impl Shown for crate::desk::ClockStyle {
    fn shown(&self) -> String {
        self.id().to_string()
    }
}

impl Shown for Motion {
    fn shown(&self) -> String {
        match self {
            Self::Snap => "snap",
            Self::Heavy => "heavy",
            Self::Glide => "glide",
            Self::Quick => "quick",
        }
        .to_string()
    }
}

catalog! {
    "Colours" {
        ink: Color = "#F6E7D8", "Text and icons";
        soft: Color = "#B9ADB5", "Secondary text";
        dim: Color = "#8A7F88", "Quiet text and labels";
        signal: Color = "#FF3A4C", "What is happening now: the marker, levels, the caret";
        accent: Color = "#FFB347", "Markings: LOCK ON, rules, warnings";
        on_accent: Color = "#120A06", "Text on the accent";
        cool: Color = "#62D0FF", "The other tone from the accent: what the dial has locked on to, where turning changes a value";
        on_cool: Color = "#06141C", "Text on the cool tone";
        hazard: Color = "#000000", "The other stripe of a hazard pair";
        good: Color = "#7CFF9A", "Good news: on, connected";
        raise: Color = "#17101A", "Small raised parts on a dark surface";
        line: Color = "#241820", "Quiet lines";
        line_strong: Color = "#3A2730", "Lines that must show, empty tracks";
        outline: Color = "#000000", "Cel outlines round every part";
        impact: Color = "#FFFFFF", "The flash of a chosen plate as it fires";
    }
    "Glass" {
        material: Material = "frost", "What surfaces are made of: glass, frost, solid or amoled";
        wheel_material: Material = "@material", "The wheel's disc";
        island_material: Material = "@material", "The island";
        panel_material: Material = "@material", "Panels, and tools that float over your work";
        see_through: Number = "0.55", "How much of what's behind shows through, 0 to 1";
        frost: Color = "#0E0911", "The tint over the blurred screen";
        frost_strength: Number = "0.5", "How strong that tint is where nothing shows through, 0 to 1";
    }
    "Armour" {
        plate_shade: Color = "#110A11", "Plates in shadow";
        plate_lit: Color = "#4A3748", "The tone laid over plates where light falls";
        plate_lit_mix: Number = "0.5", "How strong that tone is, 0 to 1";
        plate_ink: Color = "@ink", "Text and icons on plates";
        plate_opacity: Number = "0.82", "How solid plates are where nothing shows through, 0 to 1";
        hot_shade: Color = "#4A0D18", "The chosen plate in shadow";
        hot_lit: Color = "#8E1A2C", "The chosen plate in light";
        hot_ink: Color = "#FFFFFF", "Text and icons on the chosen plate";
        hot_line: Color = "#FF9AA2", "Fine lines on the chosen plate";
        hot_opacity: Number = "0.94", "How solid the chosen plate is, 0 to 1";
    }
    "Machine" {
        bezel_shade: Color = "#171017", "Bezel blocks in shadow";
        bezel_lit: Color = "#2A1F2A", "Bezel blocks in light";
        machine: Color = "#0C080D", "The bearing ring and dark machinery";
        bolt: Color = "#3A2B38", "Bolts and rivets";
        screen: Color = "#09060B", "Screens that show text";
        screen_opacity: Number = "0.86", "How solid screens are where nothing shows through, 0 to 1";
        blade_shade: Color = "#1D141C", "Shutter blades, one tone";
        blade_lit: Color = "#2A1E28", "Shutter blades, the other";
    }
    "Panels" {
        panel: Color = "#050307", "Panels and floating tools";
        panel_opacity: Number = "0.72", "How solid they are where nothing shows through, 0 to 1";
        panel_edge: Color = "@ink", "Their hairline rim";
    }
    "Island" {
        island_form: Form = "clamp", "Its body: clamp, shutter, elbow or vee";
        island_doors: Flag = "true", "Doors that open on bigger changes";
        island_top: Color = "#120C16", "No longer used, kept so older themes read";
        island_bottom: Color = "#050307", "The island's tint at the bottom";
        island_strength: Number = "0.56", "No longer used, kept so older themes read";
        island_rim: Color = "#FFFFFF", "The light along its edge";
        island_sheen: Number = "0.1", "The light across its top, 0 to 1";
        island_solid: Color = "@panel", "The island where nothing shows through";
    }
    "Dock" {
        dock_form: Form = "@island_form", "The dock's body: clamp, shutter, elbow or vee";
        dock_material: Material = "@island_material", "What the dock is made of: glass, frost, solid or amoled";
        dock_strength: Number = "@island_strength", "No longer used, kept so older themes read";
        dock_solid: Color = "@island_solid", "The dock where nothing shows through";
        dock_border: Color = "@outline", "The line round the dock and the parts on it";
        dock_border_width: Number = "@outline_width", "How thick that line is";
        dock_indicator: Color = "@signal", "The mark under an open app";
        dock_indicator_front: Color = "@hot_line", "The same mark under the app in front";
    }
    "Pointer" {
        pointer: Pointer = "blade", "The mouse pointer's design: brush, blade, wire, neon, armour, launch, console or fin";
    }
    "Switcher" {
        switcher_style: Switch = "magazine", "The Alt+Tab style this theme brings, unless you choose another: flip (Flip 3D), cascade, riffle, fan, tunnel, magazine, bulkhead, drum, ink, rail, reactor, rider, dive or sortie";
    }
    "Wallpaper" {
        wallpaper_transition: WallTransition = "soft-wipe", "No longer used, kept so older themes read: the transition is chosen in Settings, Look, Wallpaper";
        wallpaper_picker: WallPicker = "strip", "No longer used, kept so older themes read: the picker's style is chosen in Settings, Look, Wallpaper";
        wallpaper_glow: Color = "@accent", "The glow and tint Project Night Sky's own wallpaper transitions add";
        wallpaper_edge: Color = "@signal", "The bright edge of Project Night Sky's own wallpaper transitions";
    }
    "Desktop" {
        widget_frame: WidgetFrame = "none", "No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them";
        widget_ink: Color = "#F7F3EE", "No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them";
        widget_ink_dark: Color = "#15120F", "No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them";
        widget_accent: Color = "@accent", "The mark on the clock shown when you're away";
        widget_tint: Color = "@panel", "No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them";
        widget_strength: Number = "0.45", "No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them";
        widget_radius: Number = "14", "How round the Project Night Sky window's corners are, 14 as Graphite has it";
        widget_stroke: Number = "0", "No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them";
        widget_shadow: Number = "0.45", "No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them";
        clock_style: ClockStyle = "classic", "The style of the clock shown when you're away: classic, bold, poster, stack, script or tech";
        clock_font: Font = "@font_display", "Its figures";
        widget_layout: Layout = "clock@top-left+4,4", "No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them";
    }
    "Start" {
        start_style: Start = "deck", "The Start style this theme brings, unless you choose another: deck (Flight Deck) or tribunal. The older names schematic, armour, skyline, dive, orbit, visor, hive, console and folding still read, and draw Flight Deck";
        start_shadow: Color = "#030008", "The shadows Start's modules cast on what's behind them";
        start_rim: Color = "@line_strong", "The rim round Start's main screen; modules further back have a dimmer one";
    }
    "Right-click menu" {
        menu_form: Menu = "blades", "What the right-click menu is made of, unless you choose another: blades, ink, wings, trails, field, reactor, scope or console";
    }
    "Shape" {
        outline_width: Number = "1.4", "Thickness of cel outlines";
        tone_a: Color = "@accent", "A first marking colour: console blocks, the armour's fin";
        tone_b: Color = "@signal", "A second marking colour";
        tone_c: Color = "@soft", "A third marking colour";
        slot_palette: Palette = "", "A colour for each wheel slot, going round from the top, as colours with spaces between. With none, every slot is marked alike";
    }
    "Motion" {
        motion: Motion = "snap", "How parts move: snap (stiff, a hard bounce, held in steps), heavy (slower, landing hard), glide (smooth, no bounce) or quick (light and fast)";
    }
    "Type" {
        font_ui: Font = "Chakra Petch", "Everyday text";
        font_display: Font = "Shippori Mincho B1", "Large titles";
        font_mono: Font = "JetBrains Mono", "Numbers and readouts";
        font_kanji: Font = "Yu Gothic UI", "Kanji";
    }
    "Effects" {
        grain: Number = "0.12", "Film grain, 0 to 1";
        scanlines: Number = "0", "Lines across screens, 0 to 1";
        hazard_stripes: Flag = "true", "Hazard stripes on the chosen plate";
        kanji: Flag = "true", "Kanji in the bezel and on the screen";
        speed_lines: Flag = "true", "Speed lines and a flash when choosing";
        judder: Flag = "true", "The jolt when the wheel locks into place";
        corner_panels: Flag = "true", "Panels in the corners of the screen";
    }
    "Signature" {
        atmosphere: Atmosphere = "none", "Weather over the wheel while it's open: none, rain, dust, ash, embers or leaves";
        centre: Centre = "plain", "The ornament round the wheel's screen: plain, iris, accretion, shield, halo, spiral or lens";
        digits: Digits = "plain", "How the chosen thing's name changes: plain, nixie, type, sort or ink";
        glitch: Flag = "false", "Sliced, torn bands as the wheel opens and on each turn";
        trails: Flag = "false", "A trail of light behind the highlight as it moves";
        cables: Flag = "false", "Taut lines that pull each plate into place as the wheel opens";
        comet: Flag = "false", "A streak across the island when a notice arrives";
        halftone: Number = "0", "Comic print dots over the wheel, 0 to 1";
        wobble: Flag = "false", "The wheel boils slightly, like a hand-drawn frame";
        veins: Flag = "false", "Glowing lines that pulse across the wheel's disc";
    }
}

impl Theme {
    /// The theme the dock is drawn with: its own shape, glass and border
    /// where the theme sets them (the `dock_` tokens), the island's where not.
    pub fn for_dock(&self) -> Theme {
        Theme {
            island_form: self.dock_form,
            island_material: self.dock_material,
            island_strength: self.dock_strength,
            island_solid: self.dock_solid,
            outline: self.dock_border,
            outline_width: self.dock_border_width,
            ..self.clone()
        }
    }

    /// The colour of slot `i`) of a wheel with `slots`, from the slot palette
    /// going round. Where the ring closes, the last slot never takes the
    /// colour of the first beside it. A theme with no palette gives
    /// `otherwise`: each surface keeps the colour it has always had, and one
    /// with none of its own passes the accent.
    pub fn slot_colour(&self, i: usize, slots: usize, otherwise: u32) -> u32 {
        match self.slot_palette.len() {
            0 => otherwise,
            n if n >= 3 && i > 0 && i + 1 == slots && i.is_multiple_of(n) => self.slot_palette[1],
            n => self.slot_palette[i % n],
        }
    }
}
