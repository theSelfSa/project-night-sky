//! Which rule a window's app gets, and what that rule wants, from
//! `[glass]`. Free of Windows calls, so every case is a unit test.

use nightsky_engine::{GlassRule, GlassSettings};

/// `DWM_SYSTEMBACKDROP_TYPE`: what's behind the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop {
    /// The app's own.
    Leave,
    /// None at all: takes the app's own away. Only when a rule asks.
    None,
    Mica,
    Acrylic,
    Tabbed,
}

impl Backdrop {
    /// The value `DWMWA_SYSTEMBACKDROP_TYPE` takes, or None to leave it.
    pub fn dwm(self) -> Option<u32> {
        match self {
            Self::Leave => None,
            Self::None => Some(1),
            Self::Mica => Some(2),
            Self::Acrylic => Some(3),
            Self::Tabbed => Some(4),
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Some(match text.trim().to_ascii_lowercase().as_str() {
            "leave" => Self::Leave,
            "none" => Self::None,
            "mica" => Self::Mica,
            "acrylic" => Self::Acrylic,
            "tabbed" => Self::Tabbed,
            _ => return None,
        })
    }
}

/// The title bar dark or light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dark {
    Leave,
    On,
    Off,
    /// As Windows' app mode is: dark when apps are dark.
    System,
}

impl Dark {
    /// Whether to set the title dark, with Windows' apps `apps_dark` or not;
    /// None to leave it.
    pub fn wanted(self, apps_dark: bool) -> Option<bool> {
        match self {
            Self::Leave => None,
            Self::On => Some(true),
            Self::Off => Some(false),
            Self::System => Some(apps_dark),
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Some(match text.trim().to_ascii_lowercase().as_str() {
            "leave" => Self::Leave,
            "on" | "dark" => Self::On,
            "off" | "light" => Self::Off,
            "system" => Self::System,
            _ => return None,
        })
    }
}

/// `DWM_WINDOW_CORNER_PREFERENCE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corners {
    Leave,
    Round,
    Small,
    Square,
}

impl Corners {
    pub fn dwm(self) -> Option<u32> {
        match self {
            Self::Leave => None,
            Self::Square => Some(1),
            Self::Round => Some(2),
            Self::Small => Some(3),
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Some(match text.trim().to_ascii_lowercase().as_str() {
            "leave" => Self::Leave,
            "round" => Self::Round,
            "small" => Self::Small,
            "square" => Self::Square,
            _ => return None,
        })
    }
}

/// `DWMWA_COLOR_NONE`: no border at all.
pub const COLOR_NONE: u32 = 0xFFFF_FFFE;
/// `DWMWA_COLOR_DEFAULT`: the app's and Windows' own colour.
pub const COLOR_DEFAULT: u32 = 0xFFFF_FFFF;

/// A border or title colour: a `COLORREF` (`0x00bbggrr`), [`COLOR_NONE`],
/// or None to leave it.
fn colour(text: &str, none_allowed: bool) -> Result<Option<u32>, ()> {
    let t = text.trim().to_ascii_lowercase();
    if t == "leave" || t.is_empty() {
        return Ok(None);
    }
    if t == "none" {
        return if none_allowed { Ok(Some(COLOR_NONE)) } else { Err(()) };
    }
    let hex = t.strip_prefix('#').ok_or(())?;
    if hex.len() != 6 {
        return Err(());
    }
    let rgb = u32::from_str_radix(hex, 16).map_err(|_| ())?;
    let (r, g, b) = (rgb >> 16, (rgb >> 8) & 0xFF, rgb & 0xFF);
    Ok(Some(r | (g << 8) | (b << 16)))
}

/// What a window gets from outside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub backdrop: Backdrop,
    pub dark: Dark,
    pub corners: Corners,
    /// A `COLORREF` or [`COLOR_NONE`]; None leaves it.
    pub border: Option<u32>,
    pub title: Option<u32>,
    pub extend: bool,
}

/// What a rule wants for a window: its look, and the inside layer or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub look: Look,
    pub inside: bool,
    /// Which rule: the app's key in `[glass.apps]`, or None for the default.
    pub rule: Option<String>,
    /// Values a rule has that mean nothing, each as `key = value`: they are
    /// left as the app has them.
    pub unknown: Vec<String>,
}

/// Why a window is left alone, or what it gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Leave(&'static str),
    Glass(Wanted),
}

/// Who a window belongs to.
#[derive(Clone, Copy, Debug, Default)]
pub struct AppOf<'a> {
    /// The program's full path.
    pub path: &'a str,
    /// Its AppUserModelID, when it has one.
    pub app_id: Option<&'a str>,
}

/// How closely a key names this app: 3 its full path, 2 its program's
/// name, 1 its app id, 0 not at all.
pub fn names(key: &str, app: &AppOf) -> u8 {
    let key = key.trim();
    if key.is_empty() {
        return 0;
    }
    let path = app.path.replace('/', "\\");
    if key.contains(['\\', '/']) {
        return u8::from(key.replace('/', "\\").eq_ignore_ascii_case(&path)) * 3;
    }
    let file = path.rsplit('\\').next().unwrap_or("");
    let stem = file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE")).unwrap_or(file);
    if !file.is_empty() && (key.eq_ignore_ascii_case(file) || key.eq_ignore_ascii_case(stem) || key.strip_suffix(".exe").is_some_and(|k| k.eq_ignore_ascii_case(stem))) {
        return 2;
    }
    if app.app_id.is_some_and(|id| id.eq_ignore_ascii_case(key)) {
        return 1;
    }
    0
}

/// The app's own rule, if it has one: the key that names it most closely.
pub fn rule_of<'s>(settings: &'s GlassSettings, app: &AppOf) -> Option<(&'s str, &'s GlassRule)> {
    settings.apps.iter().map(|(k, r)| (names(k, app), k.as_str(), r)).filter(|(n, ..)| *n > 0).max_by_key(|(n, ..)| *n).map(|(_, k, r)| (k, r))
}

/// What `[glass]` wants for a window of this app.
pub fn decide(settings: &GlassSettings, app: &AppOf) -> Decision {
    if !settings.on {
        return Decision::Leave("Glass is off");
    }
    if settings.skip.iter().any(|k| names(k, app) > 0) {
        return Decision::Leave("on the skip list");
    }
    match rule_of(settings, app) {
        Some((_, rule)) if rule.on == Some(false) => Decision::Leave("its rule is off"),
        Some((key, rule)) => Decision::Glass(wanted(Some(rule), &settings.default, Some(key.to_string()))),
        None if settings.default.on == Some(true) => Decision::Glass(wanted(None, &settings.default, None)),
        None => Decision::Leave("no rule, and the default rule is off"),
    }
}

/// The app's rule laid over the default rule, laid over the built-in one.
fn wanted(own: Option<&GlassRule>, default: &GlassRule, rule: Option<String>) -> Wanted {
    let built = GlassRule::BUILT_IN;
    let mut unknown = Vec::new();
    let pick = |f: fn(&GlassRule) -> Option<&String>| own.and_then(f).or_else(|| f(default)).map(String::as_str);
    let text = |value: Option<&str>, usual: &str| value.unwrap_or(usual).to_string();
    let backdrop_text = text(pick(|r| r.backdrop.as_ref()), built.backdrop);
    let dark_text = text(pick(|r| r.dark.as_ref()), built.dark);
    let corners_text = text(pick(|r| r.corners.as_ref()), built.corners);
    let border_text = text(pick(|r| r.border.as_ref()), built.border);
    let title_text = text(pick(|r| r.title.as_ref()), built.title);
    let mut note = |key: &str, value: &str| unknown.push(format!("{key} = {value:?}"));
    let backdrop = Backdrop::parse(&backdrop_text).unwrap_or_else(|| {
        note("backdrop", &backdrop_text);
        Backdrop::Leave
    });
    let dark = Dark::parse(&dark_text).unwrap_or_else(|| {
        note("dark", &dark_text);
        Dark::Leave
    });
    let corners = Corners::parse(&corners_text).unwrap_or_else(|| {
        note("corners", &corners_text);
        Corners::Leave
    });
    let border = colour(&border_text, true).unwrap_or_else(|()| {
        note("border", &border_text);
        None
    });
    let title = colour(&title_text, false).unwrap_or_else(|()| {
        note("title", &title_text);
        None
    });
    let extend = own.and_then(|r| r.extend).or(default.extend).unwrap_or(built.extend);
    // The inside layer is for the apps you pick, never everything.
    let inside = own.and_then(|r| r.inside).unwrap_or(false);
    Wanted { look: Look { backdrop, dark, corners, border, title, extend }, inside, rule, unknown }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paint() -> AppOf<'static> {
        AppOf { path: r"C:\Program Files\WindowsApps\Microsoft.Paint_11\PaintApp\mspaint.exe", app_id: Some("Microsoft.Paint_8wekyb3d8bbwe!App") }
    }

    fn on(default_on: bool) -> GlassSettings {
        let mut g = GlassSettings { on: true, ..GlassSettings::default() };
        g.default.on = Some(default_on);
        g
    }

    #[test]
    fn a_key_names_an_app_by_path_name_or_id() {
        let app = paint();
        assert_eq!(names(r"c:\program files\windowsapps\microsoft.paint_11\paintapp\MSPAINT.EXE", &app), 3);
        assert_eq!(names("C:/Program Files/WindowsApps/Microsoft.Paint_11/PaintApp/mspaint.exe", &app), 3);
        assert_eq!(names("mspaint.exe", &app), 2);
        assert_eq!(names("MSPaint", &app), 2);
        assert_eq!(names("microsoft.paint_8wekyb3d8bbwe!app", &app), 1);
        assert_eq!(names("paint", &app), 0);
        assert_eq!(names(r"C:\Other\mspaint.exe", &app), 0, "a path must be the very one");
        assert_eq!(names("", &app), 0);
    }

    #[test]
    fn nothing_is_glassed_until_glass_and_a_rule_say_so() {
        let off = GlassSettings::default();
        assert_eq!(decide(&off, &paint()), Decision::Leave("Glass is off"));
        assert_eq!(decide(&on(false), &paint()), Decision::Leave("no rule, and the default rule is off"));
        let Decision::Glass(w) = decide(&on(true), &paint()) else { panic!("the default rule is on") };
        assert_eq!(w.rule, None);
        assert_eq!(w.look.backdrop, Backdrop::Acrylic, "acrylic, as Windhawk's setting was");
        assert_eq!(w.look.dark, Dark::System);
        assert_eq!((w.look.corners, w.look.border, w.look.title, w.look.extend), (Corners::Leave, None, None, false));
        assert!(!w.inside);
    }

    #[test]
    fn terminal_is_skipped_unless_taken_off_the_list() {
        let term = AppOf { path: r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal\WindowsTerminal.exe", app_id: None };
        assert_eq!(decide(&on(true), &term), Decision::Leave("on the skip list"));
        let mut g = on(true);
        g.skip.clear();
        assert!(matches!(decide(&g, &term), Decision::Glass(_)));
    }

    #[test]
    fn an_apps_rule_lays_over_the_default_and_the_closest_key_wins() {
        let mut g = on(false);
        g.default.dark = Some("on".into());
        g.default.corners = Some("square".into());
        g.apps.insert("mspaint".into(), GlassRule { backdrop: Some("mica".into()), inside: Some(true), ..Default::default() });
        g.apps.insert("Microsoft.Paint_8wekyb3d8bbwe!App".into(), GlassRule { backdrop: Some("tabbed".into()), ..Default::default() });
        let Decision::Glass(w) = decide(&g, &paint()) else { panic!("paint has a rule") };
        assert_eq!(w.rule.as_deref(), Some("mspaint"), "the name is closer than the app id");
        assert_eq!(w.look.backdrop, Backdrop::Mica);
        assert_eq!(w.look.dark, Dark::On, "from the default rule, though it's off");
        assert_eq!(w.look.corners, Corners::Square);
        assert!(w.inside);
    }

    #[test]
    fn an_apps_rule_turned_off_leaves_it_alone() {
        let mut g = on(true);
        g.apps.insert("mspaint.exe".into(), GlassRule { on: Some(false), ..Default::default() });
        assert_eq!(decide(&g, &paint()), Decision::Leave("its rule is off"));
    }

    #[test]
    fn the_inside_layer_never_comes_from_the_default_rule() {
        let mut g = on(true);
        g.default.inside = Some(true);
        let Decision::Glass(w) = decide(&g, &paint()) else { panic!() };
        assert!(!w.inside);
    }

    #[test]
    fn colours_are_read_as_windows_takes_them_and_nonsense_is_left() {
        assert_eq!(colour("#102030", true), Ok(Some(0x0030_2010)));
        assert_eq!(colour("none", true), Ok(Some(COLOR_NONE)));
        assert_eq!(colour("none", false), Err(()));
        assert_eq!(colour("leave", false), Ok(None));
        assert_eq!(colour("", false), Ok(None));
        assert_eq!(colour("#12345", false), Err(()));
        assert_eq!(colour("red", false), Err(()));
        let mut g = on(true);
        g.default.backdrop = Some("frosted".into());
        g.default.title = Some("#00ff00".into());
        g.default.border = Some("blue".into());
        let Decision::Glass(w) = decide(&g, &paint()) else { panic!() };
        assert_eq!(w.look.backdrop, Backdrop::Leave);
        assert_eq!(w.look.title, Some(0x0000_FF00));
        assert_eq!(w.look.border, None);
        assert_eq!(w.unknown, ["backdrop = \"frosted\"", "border = \"blue\""]);
    }

    #[test]
    fn dark_follows_windows_when_asked() {
        assert_eq!(Dark::System.wanted(true), Some(true));
        assert_eq!(Dark::System.wanted(false), Some(false));
        assert_eq!(Dark::Leave.wanted(true), None);
        assert_eq!(Dark::Off.wanted(true), Some(false));
        assert_eq!(Backdrop::Acrylic.dwm(), Some(3));
        assert_eq!(Backdrop::None.dwm(), Some(1));
        assert_eq!(Backdrop::Leave.dwm(), None);
        assert_eq!(Corners::Square.dwm(), Some(1));
        assert_eq!(Corners::Small.dwm(), Some(3));
    }
}
