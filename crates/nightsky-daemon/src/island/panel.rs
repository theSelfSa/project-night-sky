//! The panels that open from the taskbar, so the bar stays clear and nothing
//! sends you off to Windows: connections from the Wi-Fi icon, sound from the
//! speaker, power from the battery, the calendar and notifications from the
//! clock, the tray behind its arrow, an app's windows and the menus. They're drawn
//! in the theme's armour, open behind blast doors, and never take the focus (only
//! typing a Wi-Fi password does). A click anywhere else closes them.

use nightsky_engine::AwakeOp;
use nightsky_win::tray::Click;
use std::collections::HashMap;
use std::sync::Arc;

use nightsky_theme::Theme;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING;
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows_numerics::Matrix3x2;

use nightsky_win::system::Paired;

use super::kit::within;

use super::Art;
use super::dock::{AwakeState, NightSkyMenu, Button, DeskAsk, Desks, DockCommand, DockItem, DockStatus, LinkLine, TrayItem, WallMenu, battery_icon, cut_box, volume_icon};
use super::form;
use super::gfx::{Bitmaps, Gfx, rect};
use super::kit::{Armed, Line, clamp01, dial_mark, fitted, status_line};
use super::mass::{self, Class, Move, on_pixels};
use super::motion::{self, CASCADE_MS};
use super::nav::{self, Cursor, Turned};
use super::spring::Spring;
use super::time::{add_months, day_letters, long_date, month_name, today, week_start, weeks};
use nightsky_theme::mix;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelKind {
    /// The virtual desktops: each a card to switch to, rename, move or close.
    Desktops,
    Tray,
    /// Wi-Fi and Bluetooth.
    Links,
    Sound,
    Power,
    Calendar,
    /// An app's windows, while the pointer rests on it.
    Preview(String),
    /// An app's menu, from a right click.
    App(String),
    /// The bar's menu, from a right click on nothing.
    Bar,
    /// Project Night Sky's own menu, from a right click on its icon in the tray.
    NightSky,
    /// Quick Settings: Win+A, or a right click on Wi-Fi, the speaker or
    /// the battery.
    Quick,
    /// The wallpaper's menu, from a right click on its part.
    Wallpaper,
}

/// How far the panels keep from a screen's edge, when they stand at one.
const SCREEN_EDGE: f32 = 12.0;

/// Where a panel `w` wide is centred on a screen `screen_w` wide, `anchor`
/// being over the part that opened it: there, at the screen's left or right
/// edge or its middle, then shifted as `aim` says.
pub fn aimed(anchor: f32, w: f32, screen_w: f32, aim: nightsky_engine::Aim) -> f32 {
    use nightsky_engine::Along;
    let at = match aim.at {
        Along::Part => anchor,
        Along::Left => SCREEN_EDGE + w / 2.0,
        Along::Centre => screen_w / 2.0,
        Along::Right => screen_w - SCREEN_EDGE - w / 2.0,
    };
    at + aim.shift as f32
}

/// How long Windows waits for a second click, as you set it.
fn double_click_time() -> std::time::Duration {
    // SAFETY: a plain query.
    std::time::Duration::from_millis(unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() } as u64)
}

/// Where an app's menu can send its windows on this desktop: each other
/// desktop by name, then a new one (None). Nothing when it has none here, or
/// when Windows doesn't let Project Night Sky move windows.
fn move_targets(item: &DockItem, desks: &Desks) -> Vec<(String, Option<u128>)> {
    if item.windows.is_empty() || item.elsewhere || !desks.full || desks.ids.is_empty() {
        return Vec::new();
    }
    let others = desks.ids.iter().zip(&desks.names).enumerate().filter(|(i, _)| *i != desks.current).map(|(_, (id, name))| (name.clone(), Some(*id)));
    others.chain(std::iter::once(("New desktop".to_string(), None))).collect()
}

/// The room beside an app's windows for its menu, with the dial on them.
const MORE: f32 = 30.0;

/// Windows shown as live pictures; more than this many are listed by title
/// instead, as the taskbar does, so that every one can be reached.
const THUMBS: usize = 3;
/// The most windows a list shows.
const LISTED: usize = 12;

/// A row of window previews, up to three.
fn preview_width(windows: usize) -> f32 {
    windows.clamp(1, THUMBS) as f32 * 196.0 + 44.0
}

/// How tall a list of `windows` windows is.
fn list_height(windows: usize) -> f32 {
    windows.min(LISTED) as f32 * ROW + 24.0
}

/// The largest panel, in DIPs: the window's size.
pub const CANVAS: (f32, f32) = (680.0, 640.0);

/// Real ms since `at`: light keeps real time in every feel.
fn press_ms(at: std::time::Instant) -> f32 {
    at.elapsed().as_secs_f32() * 1000.0 // real time: a mass move, the feel in its time
}

/// A Clear all's step from one notification to the next, in the feel's times.
fn cascade_ms() -> f32 {
    CASCADE_MS * mass::weight().times
}
const MENU_W: f32 = 240.0;
const ROW: f32 = 36.0;
const LINE: f32 = 32.0;
/// Most of each list before it stops.
const TRAY_CELL: f32 = 46.0;
const NETWORKS: usize = 7;
const PAIRED: usize = 6;
const APPS: usize = 6;
const NOTES: usize = 4;

#[derive(Clone, Debug, PartialEq)]
enum Hit {
    Do(DockCommand),
    /// A slider: what it sets, and its left edge and width.
    Slide(Slider, f32, f32),
    /// Asks for this network's password.
    Password(String),
    /// The next page of notifications.
    NotesPage,
    /// The password box itself: a click gives it the keyboard back.
    PasswordField,
    /// Arms a power action: it takes a second click.
    Arm(u8),
    /// Opens an app's menu, from its windows.
    Menu(String),
    /// Opens the Desktops panel, from the bar's menu.
    Desktops,
    /// Would cut the dial off: it takes a second click too.
    Warn(DockCommand),
    /// The calendar: on a month (or a year, or ten), back, out to the
    /// months or years, onto a month (0: a year), and back to today.
    CalStep(i32),
    CalZoom,
    CalPick(i32, u32),
    CalToday,
    /// A desktop's name, to type a new one; its close button, which asks first
    /// when it has windows.
    DeskRename(u128),
    DeskClose(u128),
    /// Another panel in this one's place (Quick Settings' lists).
    OpenPanel(PanelKind),
    /// Quick Settings' accessibility shortcuts, shown or put away.
    AccessMore,
    /// Quick Settings' ways to keep the PC awake, shown or put away.
    AwakeMore,
}

/// A tile of Quick Settings: what it shows, and what a click on it does.
#[derive(Clone, Debug, PartialEq)]
struct Tile {
    /// Kept by this as its light moves.
    key: &'static str,
    icon: &'static str,
    label: &'static str,
    /// Under the label: the network, or On and Off.
    detail: String,
    on: bool,
    hit: Hit,
    /// The list behind it (Wi-Fi's networks, Bluetooth's devices), on its right.
    more: Option<Hit>,
}

/// Quick Settings' tiles, in Windows' order, for what this PC has: a
/// switch Windows can't read isn't shown. `asked` is what a click just
/// asked for, shown until Windows says the same.
fn quick_tiles(s: &DockStatus, asked: &[(nightsky_win::quick::Toggle, bool)], wifi_asked: Option<bool>, bt_asked: Option<bool>, access_open: bool) -> Vec<Tile> {
    use nightsky_win::quick::Toggle as T;
    let words = |on: bool| if on { "On".to_string() } else { "Off".to_string() };
    let mut tiles = Vec::new();
    if let Some(truth) = s.wifi_on {
        let on = wifi_asked.unwrap_or(truth);
        let detail = match (&s.network, on) {
            (Some((ssid, _)), true) => ssid.clone(),
            (None, true) if s.location_off => "On".into(),
            (None, true) => "Not connected".into(),
            _ => "Off".into(),
        };
        let icon = match (&s.network, on) {
            (Some((_, q)), true) => signal_icon(*q),
            (_, true) => "wifi0",
            _ => "wifi_off",
        };
        tiles.push(Tile { key: "wifi", icon, label: "Wi-Fi", detail, on, hit: Hit::Do(DockCommand::Wifi(!on)), more: Some(Hit::OpenPanel(PanelKind::Links)) });
    }
    if let Some(truth) = s.bluetooth_on {
        let on = bt_asked.unwrap_or(truth);
        let connected = s.paired.iter().filter(|p| p.connected).count();
        let detail = if !on { "Off".into() } else if connected > 0 { format!("{connected} connected") } else { "On".into() };
        // Off cuts the dial: that asks for a second click, as in Links.
        let click = DockCommand::Bluetooth(!on);
        let hit = if on && s.dial { Hit::Warn(click) } else { Hit::Do(click) };
        tiles.push(Tile { key: "bt", icon: "bluetooth", label: "Bluetooth", detail, on, hit, more: Some(Hit::OpenPanel(PanelKind::Links)) });
    }
    let others: [(T, &'static str, &'static str, &'static str); 5] = [
        (T::Airplane, "airplane", "airplane", "Airplane mode"),
        (T::EnergySaver, "saver", "saver", "Energy saver"),
        (T::NightLight, "night", "night_light", "Night light"),
        (T::DoNotDisturb, "dnd", "dnd", "Do not disturb"),
        (T::Hotspot, "hotspot", "hotspot", "Mobile hotspot"),
    ];
    for (toggle, key, icon, label) in others {
        let Some(truth) = s.quick.get(toggle) else { continue };
        let on = asked.iter().find(|(t, _)| *t == toggle).map_or(truth, |(_, want)| *want);
        tiles.push(Tile { key, icon, label, detail: words(on), on, hit: Hit::Do(DockCommand::Quick(toggle, !on)), more: None });
    }
    if s.awake.offered {
        let on = s.awake.until.is_some();
        let op = if on { AwakeOp::Off } else { AwakeOp::Toggle };
        tiles.push(Tile { key: "awake", icon: "awake", label: "Keep awake", detail: s.awake.until.clone().unwrap_or("Off".into()), on, hit: Hit::Do(DockCommand::Awake(op)), more: Some(Hit::AwakeMore) });
    }
    if !s.quick.access.is_empty() {
        let on = s.quick.access.iter().filter(|(_, on)| *on).count();
        let detail = if on == 0 { "Off".into() } else { format!("{on} on") };
        tiles.push(Tile { key: "access", icon: "access", label: "Accessibility", detail, on: access_open || on > 0, hit: Hit::AccessMore, more: None });
    }
    tiles
}

/// The ways to keep it awake, as Quick Settings lists them: the icon, the
/// words, whether it's on that way, and what it asks for.
fn awake_ways(s: &AwakeState) -> Vec<(&'static str, String, bool, AwakeOp)> {
    let mut ways = vec![
        ("awake", "Until I turn it off".to_string(), s.by_hand, AwakeOp::On),
        ("timer", "For 1 hour".to_string(), false, AwakeOp::For(60)),
        ("timer", "For 2 hours".to_string(), false, AwakeOp::For(120)),
    ];
    ways.extend(s.apps.iter().map(|(exe, name)| {
        let on = s.with.as_ref().is_some_and(|w| w.eq_ignore_ascii_case(exe));
        ("window", format!("While {name} runs"), on, if on { AwakeOp::Off } else { AwakeOp::While(Some(exe.clone())) })
    }));
    ways
}

/// Each accessibility shortcut's icon in Quick Settings' list.
fn access_icon(access: nightsky_win::quick::Access) -> &'static str {
    use nightsky_win::quick::Access as A;
    match access {
        A::Magnifier => "zoom",
        A::ColorFilters => "color_filters",
        A::Narrator => "access",
        A::MonoAudio => "speaker",
        A::LiveCaptions => "captions",
        A::StickyKeys => "keyboard",
    }
}

/// Quick Settings' tiles: three to a row, this tall, this far apart.
const TILES_ACROSS: usize = 3;
const TILE_H: f32 = 66.0;
const TILE_GAP: f32 = 8.0;

/// How far out the calendar is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zoom {
    Days,
    Months,
    Years,
}

/// What the calendar shows, and how it's moving.
struct Calendar {
    /// The month on show.
    view: (i32, u32),
    zoom: Zoom,
    /// Sliding on from the month before (-1) or after (1), to 0.
    slide: Spring,
    /// Growing in after a zoom, 0 to 1.
    zoom_in: Spring,
    /// The region's first day of the week, Monday 0.
    start: u32,
    /// The day it was last drawn on, so midnight turns the page.
    drawn: (i32, u32, u32),
}

impl Calendar {
    fn new() -> Self {
        let (y, m, d) = today();
        Self { view: (y, m), zoom: Zoom::Days, slide: Spring::mass(0.0, Class::Medium), zoom_in: Spring::mass(1.0, Class::Light), start: 0, drawn: (y, m, d) }
    }

    /// Back on today's month, at the region's week.
    fn reset(&mut self) {
        let (y, m, _) = today();
        self.view = (y, m);
        self.zoom = Zoom::Days;
        self.slide.snap(0.0);
        self.zoom_in.snap(1.0);
        self.start = week_start();
    }

    /// On by `by` months, years or decades, sliding.
    fn step(&mut self, by: i32) {
        let (y, m) = self.view;
        self.view = match self.zoom {
            Zoom::Days => add_months(y, m, by),
            Zoom::Months => (y + by, m),
            Zoom::Years => (y + 10 * by, m),
        };
        if !motion::calm() {
            self.slide.snap(by.signum() as f32);
        }
        self.slide.to(0.0);
    }

    fn zoomed(&mut self, zoom: Zoom) {
        self.zoom = zoom;
        self.zoom_in.snap(0.0);
        self.zoom_in.to(1.0);
    }

    fn moving(&self) -> bool {
        !self.slide.settled() || !self.zoom_in.settled() || today() != self.drawn
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Slider {
    Volume,
    Brightness,
    App(String),
}

/// What it needs from the bar to draw.
pub struct Seen<'a> {
    pub status: &'a DockStatus,
    pub tray: &'a [TrayItem],
    pub item: Option<&'a DockItem>,
}

/// What a panel's frame and margins take from its height.
const PADDING: f32 = 26.0;
/// How long a second click is waited for: the Bluetooth switch, Quit, Restart and Shut down.
const WARNING: std::time::Duration = std::time::Duration::from_secs(4);
/// How often a countdown on show is drawn.
const COUNTING: std::time::Duration = std::time::Duration::from_millis(33);
/// How long a switch shows what was asked for before going back to the truth.
const ASKED: std::time::Duration = std::time::Duration::from_secs(5);
/// How long Wi-Fi gets to find any network before the panel says it didn't.
const SEARCHING: std::time::Duration = std::time::Duration::from_secs(12);
/// How often something waiting on a time is looked at.
const WAITING: std::time::Duration = std::time::Duration::from_millis(100);

/// Where a device has got to, if it's being followed.
fn link_of<'a>(s: &'a DockStatus, name: &str) -> Option<&'a LinkLine> {
    s.links.iter().find(|l| nightsky_win::bt_audio::same(&l.name, name))
}

/// Paired headphones and speakers not connected yet, as many as the list can take.
fn waiting(s: &DockStatus) -> impl Iterator<Item = &Paired> {
    s.paired.iter().filter(|p| p.audio && !p.connected).take(5usize.saturating_sub(s.outputs.len().min(4)))
}

pub struct Panel {
    /// The body's height, which follows what's in it.
    height: Spring,
    /// Where the Wi-Fi and Bluetooth switches' knobs are.
    knobs: [Spring; 2],
    /// Lines the Wi-Fi and Bluetooth lists have held since this panel opened.
    /// Their room is kept when a radio goes off, so nothing moves under the
    /// pointer and a second click can't land on the other switch.
    held: [usize; 2],
    /// What a switch was just set to: it shows that at once, and Windows
    /// catches up. If it never does, it goes back to the truth.
    asked: [Option<(bool, std::time::Instant)>; 2],
    /// The warning on the Bluetooth switch or Quit, while it waits for its second click.
    warned: Option<Armed>,
    /// The Bluetooth device being connected or let go, what was asked, and when.
    /// When what's waiting on a time was last looked at.
    looked: std::time::Instant,
    /// Just opened: it takes its height at once.
    fresh: bool,
    pub kind: Option<PanelKind>,
    open: Spring,
    /// Where it's centred on screen, in DIPs from the left of the screen:
    /// over the part that opened it, before [`Self::aims`] moves it.
    pub anchor: f32,
    /// Where each panel stands along the screen (`[panels]`).
    pub aims: nightsky_engine::PanelsSettings,
    pointer: Option<(f32, f32)>,
    hits: Vec<(D2D_RECT_F, Hit)>,
    dragging: Option<(Slider, f32, f32)>,
    /// The value shown while dragging, ahead of the system's answer.
    dragged: Option<(Slider, f32)>,
    bitmaps: Bitmaps<usize>,
    thumbs: HashMap<isize, isize>,
    dirty: bool,
    closing: bool,
    /// The network whose password is being typed, and what's typed.
    pub password: Option<(String, String)>,
    /// A power action waiting for its second click, and until when.
    armed: Option<(u8, Armed)>,
    /// The window behind Project Night Sky's icon in the tray.
    own_icon: isize,
    /// Which page of notifications shows, when there are more than fit.
    notes_page: usize,
    /// The password box wants the keyboard (again).
    refocus: bool,
    /// An app's recent files, for its menu: (key, [(name, path)]).
    recent: Option<(String, Vec<(String, String)>)>,
    /// A tray icon clicked once, waiting out the double-click time for a second.
    tray_click: Option<(isize, u32, Armed)>,
    /// Where the panel's window is on screen, and its scale: what the dial
    /// chooses is pointed out to its app there.
    origin: Option<(i32, i32, f32)>,
    /// The dial's highlight over `hits`, and where it was when the frame began.
    cursor: Cursor,
    focus: Option<D2D_RECT_F>,
    /// When the knob last changed a slider.
    turned: Option<std::time::Instant>,
    /// The note the dial opened, and where the highlight goes back to.
    reading: Option<u32>,
    back_to: Option<usize>,
    /// How tall it can be on this screen.
    room: f32,
    /// What was just pressed, and when.
    pressed: Option<(D2D_RECT_F, std::time::Instant)>,
    /// When it started looking for networks, while it's still expecting some.
    searching: Option<std::time::Instant>,
    /// The calendar's month and motion.
    calendar: Calendar,
    /// What the pointer lights, fading in and out: by where it is in the panel.
    glows: Vec<(Spot, Spring, bool)>,
    /// Where the content's top left is this frame, which glows are kept by.
    well_at: (f32, f32),
    /// Each slider's level as shown, gliding to what it's set to.
    levels: Vec<(Slider, Spring)>,
    /// A slider was let go of: what it was set to shows until Windows agrees.
    released: Option<std::time::Instant>,
    /// The body's width, and the middle it's centred on, which move together
    /// when one panel becomes another.
    width: Spring,
    slide_x: Spring,
    /// The contents fading in, when one panel becomes another.
    content_in: Spring,
    /// An app's recent files fading in, as they arrive.
    recent_in: Spring,
    /// Rows by what they show, gliding to their lines as a list changes:
    /// (what, its line from the top of the panel, seen this frame).
    rows: Vec<(String, Spring, bool)>,
    /// Notifications being cleared, and when; Clear all, and when.
    clearing: Vec<(u32, std::time::Instant)>,
    clear_all: Option<std::time::Instant>,
    /// Where the calendar's grid and the notifications are, for the wheel.
    cal_area: Option<D2D_RECT_F>,
    notes_area: Option<D2D_RECT_F>,
    note_pages: usize,
    /// The dial's highlight gliding to what it's on: left, top, width, height, and how shown.
    marked: [Spring; 4],
    marked_a: Spring,
    /// Drawn at least once since it opened: what's in `hits` is this panel's.
    drawn: bool,
    /// A desktop being renamed: which, and what's typed.
    /// The desktop whose name is being typed (by id), and the name so far.
    pub renaming: Option<(u128, String)>,
    /// A desktop's close waiting for its second click, and each desktop's window count.
    desk_armed: Option<(u128, Armed)>,
    /// Each desktop's windows, and its name (and whether it's its own), by id.
    desk_windows: Vec<(u128, usize)>,
    desk_name: Vec<(u128, String, bool)>,
    /// The first card shown, when there are more than fit.
    desk_first: usize,
    /// What Quick Settings' tiles were just set to, and when: shown at once
    /// until Windows says the same, or [`ASKED`] passes.
    quick_asked: Vec<(nightsky_win::quick::Toggle, bool, std::time::Instant)>,
    /// Quick Settings' accessibility shortcuts are shown.
    access_open: bool,
    awake_open: bool,
    /// Each tile's fill, crossing over as it's switched.
    tile_fill: Vec<(&'static str, Spring)>,
}

/// Where something is in a panel, to the DIP: left and top from the content's corner, width, height.
type Spot = (i32, i32, i32, i32);

/// How long a slider let go of shows what it was set to, while Windows catches up.
const HOLD: std::time::Duration = std::time::Duration::from_millis(1500);

/// A desktop's card in the Desktops panel.
const CARD: f32 = 56.0;
/// The longest a desktop's name can be typed.
const DESK_NAME: usize = 40;

/// The grid's room under the calendar's two heading lines.
const GRID: f32 = 200.0;

/// The room under a box for saying how to fill it.
const HINT: f32 = 36.0;

/// How to get text into a box from where you're sitting.
fn typing_hint(s: &DockStatus) -> &'static str {
    if s.dial && s.type_wheel {
        "On the dial: hold the lower left key and pick Type, then hold Space when it's done. Back cancels."
    } else {
        "Type it on your keyboard."
    }
}

fn signal_icon(quality: u32) -> &'static str {
    match quality {
        75.. => "wifi4",
        50.. => "wifi3",
        25.. => "wifi2",
        _ => "wifi1",
    }
}

impl Panel {
    pub fn new() -> Self {
        Self {
            kind: None,
            // It opens as a heavy body and closes as one; it morphs, and its
            // rows move, as Medium; a switch's knob is a Detent.
            open: Spring::heavy(0.0),
            height: Spring::mass(0.0, Class::Medium),
            knobs: [Spring::mass(0.0, Class::Detent), Spring::mass(0.0, Class::Detent)],
            held: [0, 0],
            asked: [None, None],
            warned: None,
            own_icon: 0,
            notes_page: 0,
            refocus: false,
            recent: None,
            tray_click: None,
            origin: None,
            looked: std::time::Instant::now(),
            anchor: 0.0,
            aims: nightsky_engine::PanelsSettings::default(),
            pointer: None,
            hits: Vec::new(),
            dragging: None,
            dragged: None,
            bitmaps: Bitmaps::new(49),
            thumbs: HashMap::new(),
            dirty: false,
            fresh: true,
            closing: false,
            password: None,
            armed: None,
            cursor: Cursor::default(),
            focus: None,
            turned: None,
            reading: None,
            back_to: None,
            room: CANVAS.1 - 12.0,
            pressed: None,
            searching: None,
            calendar: Calendar::new(),
            glows: Vec::new(),
            well_at: (0.0, 0.0),
            levels: Vec::new(),
            released: None,
            width: Spring::mass(0.0, Class::Medium),
            slide_x: Spring::mass(0.0, Class::Medium),
            content_in: Spring::mass(1.0, Class::Light),
            recent_in: Spring::mass(1.0, Class::Light),
            rows: Vec::new(),
            clearing: Vec::new(),
            clear_all: None,
            cal_area: None,
            notes_area: None,
            note_pages: 1,
            marked: [Spring::mass(0.0, Class::Medium), Spring::mass(0.0, Class::Medium), Spring::mass(0.0, Class::Medium), Spring::mass(0.0, Class::Medium)],
            marked_a: Spring::mass(0.0, Class::Light),
            drawn: false,
            renaming: None,
            desk_armed: None,
            desk_windows: Vec::new(),
            desk_name: Vec::new(),
            desk_first: 0,
            quick_asked: Vec::new(),
            access_open: false,
            awake_open: false,
            tile_fill: Vec::new(),
        }
    }

    /// A box in it is taking typing: a Wi-Fi password or a desktop's name.
    pub fn typing(&self) -> bool {
        self.password.is_some() || self.renaming.is_some()
    }

    /// How lit `r` is, 0 to 1: the pointer or the dial on it brings it up, and
    /// it fades back after. Kept by where it is in the panel, so it holds while
    /// the panel grows.
    fn glow(&mut self, r: D2D_RECT_F) -> f32 {
        let on = self.lit(r);
        let (x, y) = self.well_at;
        let key = ((r.left - x).round() as i32, (r.top - y).round() as i32, (r.right - r.left).round() as i32, (r.bottom - r.top).round() as i32);
        match self.glows.iter_mut().find(|(k, ..)| *k == key) {
            Some((_, glow, seen)) => {
                *seen = true;
                glow.to(if on { 1.0 } else { 0.0 });
                clamp01(glow.value)
            }
            None if on => {
                let mut glow = Spring::mass(0.0, Class::Light);
                glow.to(1.0);
                self.glows.push((key, glow, true));
                0.0
            }
            None => 0.0,
        }
    }

    /// The faint fill behind something lit.
    fn shade(g: &Gfx, tk: &Theme, r: D2D_RECT_F, lit: f32, strength: f32, a: f32) {
        if lit > 0.01 {
            g.fill_round(r, 0.0, tk.ink, strength * lit * a);
        }
    }

    /// Where a row showing `what` is drawn, for its line at `y`: it glides
    /// there when the list changes, and starts there when it first shows.
    fn row_y(&mut self, what: String, y: f32) -> f32 {
        let top = self.well_at.1;
        match self.rows.iter_mut().find(|(k, ..)| *k == what) {
            Some((_, at, seen)) => {
                *seen = true;
                at.to(y - top);
                // On whole device pixels as it glides.
                on_pixels(at.value, self.origin.map_or(1.0, |o| o.2)) + top
            }
            None => {
                self.rows.push((what, Spring::mass(y - top, Class::Medium), true));
                y
            }
        }
    }

    /// How far a notification on its way out has gone, 0 to 1, by its place in
    /// the list: each goes as Medium, and with Clear all each starts a cascade
    /// step after the one above it.
    fn going(&self, id: u32, place: usize) -> f32 {
        let gone = Move::new(Class::Medium);
        let ms = |at: std::time::Instant| at.elapsed().as_secs_f32() * 1000.0; // real time: a mass move, the feel in its time
        let one = self.clearing.iter().find(|(i, _)| *i == id).map_or(0.0, |(_, at)| gone.at(ms(*at)));
        let all = self.clear_all.map_or(0.0, |at| gone.at(ms(at) - place as f32 * cascade_ms()));
        clamp01(one.max(all))
    }

    /// Something on its way out is still moving.
    fn clearing_moves(&self) -> bool {
        let gone = Move::new(Class::Medium).ms;
        let ms = |at: &std::time::Instant| at.elapsed().as_secs_f32() * 1000.0; // real time: a mass move, the feel in its time
        self.clearing.iter().any(|(_, at)| ms(at) < gone) || self.clear_all.as_ref().is_some_and(|at| ms(at) < gone + 12.0 * cascade_ms())
    }

    /// A wheel turn over the panel: a slider under it moves, the calendar
    /// goes a month (or a year) on, the notifications go a page on.
    pub fn wheel(&mut self, delta: i32) -> Option<DockCommand> {
        let (x, y) = self.pointer?;
        let notches = delta as f32 / 120.0;
        let hit = self.hits.iter().rev().find(|(r, _)| inside(*r, x, y)).map(|(_, h)| h.clone());
        if let Some(Hit::Slide(slider, ..)) = hit {
            let now = self.levels.iter().find(|(s, _)| *s == slider).map_or(0.0, |(_, l)| l.target);
            let level = clamp01(now + notches * 0.02);
            self.dragged = Some((slider.clone(), level));
            self.released = Some(std::time::Instant::now());
            self.dirty = true;
            return Some(asks(&slider, level));
        }
        if self.kind == Some(PanelKind::Desktops) {
            // More desktops than fit: the wheel goes through them.
            self.desk_first = (self.desk_first as i32 + if delta > 0 { -1 } else { 1 }).max(0) as usize;
            self.dirty = true;
            return None;
        }
        if self.kind == Some(PanelKind::Calendar) {
            let by = if delta > 0 { -1 } else { 1 };
            if self.cal_area.is_some_and(|r| inside(r, x, y)) {
                self.calendar.step(by);
            } else if self.notes_area.is_some_and(|r| inside(r, x, y)) {
                self.notes_page = (self.notes_page as i32 + by).clamp(0, self.note_pages.saturating_sub(1) as i32) as usize;
            }
            self.dirty = true;
        }
        None
    }

    pub fn is_open(&self) -> bool {
        self.kind.is_some() && !self.closing
    }

    /// Opens `kind`, or closes it when it's already what's open.
    pub fn toggle(&mut self, kind: PanelKind, anchor: f32) {
        if self.kind.as_ref() == Some(&kind) && !self.closing {
            self.close();
            return;
        }
        self.open_it(kind, anchor);
    }

    pub fn open_it(&mut self, kind: PanelKind, anchor: f32) {
        // One open already becomes this one where it is: it slides and changes
        // size, and what's in it crosses over, as Windows' flyouts do.
        let morph = self.is_open() && self.drawn && self.kind.as_ref() != Some(&kind);
        if self.kind.as_ref() != Some(&kind) {
            self.clear_thumbs();
        }
        if kind == PanelKind::Calendar && self.kind != Some(PanelKind::Calendar) {
            self.calendar.reset();
        }
        self.kind = Some(kind);
        self.anchor = anchor;
        self.closing = false;
        self.password = None;
        self.renaming = None;
        self.desk_armed = None;
        self.armed = None;
        self.reading = None;
        self.searching = (self.kind == Some(PanelKind::Links)).then(std::time::Instant::now);
        if self.cursor.at().is_some() {
            self.cursor.start();
        }
        if morph {
            self.content_in.snap(0.0);
            self.content_in.to(1.0);
            self.slide_x.to(anchor);
            self.rows.clear();
        } else {
            self.open = Spring::heavy(0.0);
            self.open.to(1.0);
            self.slide_x.snap(anchor);
            self.content_in.snap(1.0);
            self.fresh = true;
            self.rows.clear();
            self.glows.clear();
        }
        self.drawn = false;
        self.clearing.clear();
        self.clear_all = None;
        self.held = [0, 0];
        self.warned = None;
        self.dirty = true;
    }

    pub fn close(&mut self) {
        if self.kind.is_some() {
            self.closing = true;
            // It goes as a Heavy close: quicker than it came, eased in, a hard cut.
            self.open.to(0.0);
            self.dirty = true;
            self.dragging = None;
            self.dragged = None;
            self.cursor.stop();
            self.password = None;
            self.renaming = None;
        }
    }

    /// How tall a panel can be, in DIPs: a big size on a short screen leaves less.
    pub fn set_room(&mut self, tall: f32) {
        let tall = tall.min(CANVAS.1 - 12.0);
        if tall != self.room {
            self.room = tall;
            self.dirty = true;
        }
    }

    /// How many networks and paired devices there is room for.
    fn list_room(&self, s: &DockStatus) -> (usize, usize) {
        let typing = if self.password.is_some() { 44.0 + HINT } else { 0.0 };
        let spare = ((self.room - 74.0 - PADDING - typing) / LINE).max(2.0) as usize;
        share(s.networks.len().clamp(1, NETWORKS), s.paired.len().clamp(1, PAIRED), spare)
    }

    /// How many apps there is room for, under the outputs.
    fn app_room(&self, s: &DockStatus) -> usize {
        let spare = ((self.room - 108.0 - PADDING) / LINE).max(1.0) as usize;
        spare.saturating_sub(s.outputs.len().clamp(1, 4) + waiting(s).count()).clamp(1, APPS)
    }

    /// Which desktops' cards there's room for: (the first, how many). The
    /// one you're on, or being renamed, stays in view.
    fn desk_room(&self, s: &DockStatus) -> (usize, usize) {
        let d = &s.desks;
        let n = d.names.len().max(1);
        let note = if d.full { 0.0 } else { 40.0 };
        let typing = if self.renaming.is_some() { HINT } else { 0.0 };
        let fits = (((self.room - 30.0 - ROW - PADDING - note - typing) / CARD) as usize).clamp(1, n);
        let keep = self.renaming.as_ref().and_then(|(id, _)| d.ids.iter().position(|x| x == id));
        let mut first = self.desk_first.min(n - fits);
        if let Some(k) = keep {
            first = first.min(k).max((k + 1).saturating_sub(fits));
        }
        (first, fits)
    }

    /// How many notifications there is room for, under the calendar.
    fn note_room(&self) -> usize {
        (((self.room - 80.0 - GRID - PADDING) / 46.0) as usize).clamp(1, NOTES)
    }

    fn clear_thumbs(&mut self) {
        for (_, thumb) in self.thumbs.drain() {
            // SAFETY: a handle we registered.
            let _ = unsafe { DwmUnregisterThumbnail(thumb) };
        }
    }

    pub fn repaint(&mut self) {
        self.dirty = true;
    }

    /// Lets go of its bitmaps (the graphics are going away).
    pub fn forget(&mut self) {
        self.bitmaps.clear();
        self.dirty = true;
    }

    /// The password box asked for the keyboard; true once.
    pub fn take_refocus(&mut self) -> bool {
        std::mem::take(&mut self.refocus)
    }

    /// Text pasted into the password box.
    pub fn paste(&mut self, text: &str) {
        if let Some((_, typed)) = self.renaming.as_mut() {
            let room = DESK_NAME.saturating_sub(typed.chars().count());
            typed.extend(text.chars().filter(|c| !c.is_control()).take(room));
            self.dirty = true;
        }
        if let Some((_, typed)) = self.password.as_mut() {
            typed.extend(text.chars().filter(|c| !c.is_control()));
            self.dirty = true;
        }
    }

    /// Where the panel's window is on screen, in pixels, and its scale.
    pub fn set_origin(&mut self, x: i32, y: i32, scale: f32) {
        self.origin = Some((x, y, scale));
    }

    /// The middle of `r`, a spot on the panel, on the screen.
    fn on_screen(&self, r: D2D_RECT_F) -> (i32, i32) {
        let (x, y, scale) = self.origin.unwrap_or((0, 0, 1.0));
        (x + ((r.left + r.right) / 2.0 * scale) as i32, y + ((r.top + r.bottom) / 2.0 * scale) as i32)
    }

    /// The tray icon the pointer is on, other than Project Night Sky's own.
    pub fn tray_hovered(&self) -> Option<(isize, u32)> {
        if self.kind != Some(PanelKind::Tray) || self.closing {
            return None;
        }
        let (x, y) = self.pointer?;
        self.hits.iter().rev().find_map(|(r, hit)| match hit {
            Hit::Do(DockCommand::Tray { owner, id, .. }) if *owner != self.own_icon && inside(*r, x, y) => Some((*owner, *id)),
            _ => None,
        })
    }

    pub fn moving(&self) -> bool {
        let counting = self.warned.is_some() || self.armed.is_some() || self.tray_click.is_some();
        let waiting = counting || self.asked.iter().any(Option::is_some) || !self.quick_asked.is_empty() || self.searching.is_some();
        let beat = if counting { COUNTING } else { WAITING };
        let pressed = self.pressed.is_some_and(|(_, at)| press_ms(at) < mass::LIGHT_CUT_MS);
        let glides = self.glows.iter().any(|(_, g, _)| !g.settled()) || self.levels.iter().any(|(_, l)| !l.settled()) || self.rows.iter().any(|(_, r, _)| !r.settled()) || self.tile_fill.iter().any(|(_, f)| !f.settled());
        let morphs = !self.width.settled() || !self.slide_x.settled() || !self.content_in.settled() || !self.recent_in.settled() || !self.marked_a.settled() || self.marked.iter().any(|m| !m.settled());
        let calendar = self.kind == Some(PanelKind::Calendar) && self.calendar.moving();
        // The spinner while it looks for networks turns every frame.
        let spinning = self.kind == Some(PanelKind::Links) && self.searching.is_some();
        self.kind.is_some()
            && (self.dirty || pressed || glides || morphs || calendar || spinning || self.clearing_moves() || self.bitmaps.fading() || !self.open.settled() || !self.height.settled() || self.knobs.iter().any(|k| !k.settled()) || (waiting && self.looked.elapsed() >= beat))
    }

    /// Whatever has waited long enough goes, whichever panel is open: only the
    /// Links panel draws these, so it can't be left to that.
    fn let_go(&mut self) {
        self.looked = std::time::Instant::now();
        for asked in &mut self.asked {
            if asked.is_some_and(|(_, at)| at.elapsed() > ASKED) {
                *asked = None;
            }
        }
        let asked = self.quick_asked.len();
        self.quick_asked.retain(|(.., at)| at.elapsed() <= ASKED);
        if self.quick_asked.len() != asked {
            self.dirty = true;
        }
        let now = std::time::Instant::now();
        if self.warned.is_some_and(|w| w.over(now)) {
            self.warned = None;
            self.dirty = true;
        }
        if self.armed.is_some_and(|(_, w)| w.over(now)) {
            self.armed = None;
            self.dirty = true;
        }
        // No second click came: the app has its click, and the tray goes.
        if self.tray_click.is_some_and(|(.., w)| w.over(now)) {
            self.tray_click = None;
            if self.kind == Some(PanelKind::Tray) {
                self.close();
            }
        }
        if self.searching.is_some_and(|at| at.elapsed() > SEARCHING) {
            self.searching = None;
            self.dirty = true;
        }
    }

    pub fn step(&mut self, dt: f32) {
        self.let_go();
        self.open.step(dt);
        self.height.step(dt);
        for knob in &mut self.knobs {
            knob.step(dt);
        }
        for (_, glow, _) in &mut self.glows {
            glow.step(dt);
        }
        self.glows.retain(|(_, g, _)| g.target > 0.5 || g.value > 0.01);
        for (_, level) in &mut self.levels {
            level.step(dt);
        }
        for (_, row, _) in &mut self.rows {
            row.step(dt);
        }
        for (_, fill) in &mut self.tile_fill {
            fill.step(dt);
        }
        for spring in [&mut self.width, &mut self.slide_x, &mut self.content_in, &mut self.recent_in, &mut self.marked_a, &mut self.calendar.slide, &mut self.calendar.zoom_in] {
            spring.step(dt);
        }
        for m in &mut self.marked {
            m.step(dt);
        }
        if self.closing && self.open.value < 0.03 {
            self.kind = None;
            self.closing = false;
            self.clear_thumbs();
        }
    }

    /// This panel's size, in DIPs.
    fn size(&self, seen: &Seen) -> (f32, f32) {
        let s = seen.status;
        match &self.kind {
            Some(PanelKind::Tray) => {
                let n = seen.tray.len().max(1);
                let cols = n.min(6);
                let rows = n.div_ceil(6);
                ((cols as f32 * TRAY_CELL + 64.0).max(250.0), rows as f32 * TRAY_CELL + PADDING + 46.0)
            }
            Some(PanelKind::Links) => {
                let rows = |on: Option<bool>, n: usize, most: usize, held: usize| (if on == Some(true) { n.clamp(1, most) } else { 0 }).max(held) as f32 * LINE;
                let (networks, paired) = self.list_room(s);
                let wifi = rows(s.wifi_on, s.networks.len(), networks, self.held[0]);
                let bt = rows(s.bluetooth_on, s.paired.len(), paired, self.held[1]);
                let typing = if self.password.is_some() { 44.0 + HINT } else { 0.0 };
                (380.0, 74.0 + PADDING + wifi + bt + typing)
            }
            Some(PanelKind::Sound) => {
                let lines = (s.outputs.len().min(4) + waiting(s).count()).max(1) + s.apps.len().min(self.app_room(s));
                (400.0, 82.0 + PADDING + if s.apps.is_empty() { 0.0 } else { 26.0 } + lines as f32 * LINE)
            }
            Some(PanelKind::Power) => (340.0, 108.0 + PADDING + if s.brightness.is_some() { 40.0 } else { 0.0 } + if s.battery.is_some() { 78.0 } else { 0.0 }),
            Some(PanelKind::Calendar) => {
                let notes = match &s.notes {
                    Some(notes) if notes.is_empty() => 48.0,
                    // Opened by the dial, one note takes the room of all of them.
                    Some(_) if self.reading.is_some() => 24.0 + self.note_room() as f32 * 46.0,
                    Some(notes) => 24.0 + notes.len().min(self.note_room()) as f32 * 46.0,
                    None => 38.0,
                };
                (340.0, 56.0 + GRID + PADDING + notes)
            }
            Some(PanelKind::Preview(_)) => {
                let more = if self.cursor.at().is_some() { MORE } else { 0.0 };
                match seen.item.map_or(1, |i| i.windows.len()) {
                    n if n > THUMBS => (MENU_W + 120.0 + more, list_height(n)),
                    n => (preview_width(n) + more, 176.0),
                }
            }
            Some(PanelKind::App(key)) => {
                let lines = if seen.item.is_some_and(|i| !i.windows.is_empty()) { 3.0 } else { 2.0 };
                let moves = seen.item.map_or(0, |i| move_targets(i, &s.desks).len());
                let moving = if moves > 0 { 22.0 + moves as f32 * ROW } else { 0.0 };
                (MENU_W, lines * ROW + 24.0 + PADDING + moving + self.recent_of(key).map_or(0.0, |r| 22.0 + r.len() as f32 * ROW))
            }
            Some(PanelKind::Bar) => (MENU_W, 3.0 * ROW + 24.0 + PADDING),
            Some(PanelKind::Desktops) => {
                let n = self.desk_room(s).1 as f32;
                let note = if s.desks.full { 0.0 } else { 40.0 };
                let typing = if self.renaming.is_some() { HINT } else { 0.0 };
                (400.0, 30.0 + n * CARD + ROW + PADDING + note + typing)
            }
            Some(PanelKind::NightSky) => (300.0, 7.0 * ROW + 46.0 + PADDING),
            Some(PanelKind::Wallpaper) => {
                let sets = wall_sets(&s.wall).len();
                let sets = if sets > 0 { 22.0 + sets as f32 * ROW } else { 0.0 };
                (MENU_W, WALL_ROWS as f32 * ROW + 24.0 + PADDING + sets)
            }
            Some(PanelKind::Quick) => {
                let tiles = quick_tiles(s, &[], None, None, self.access_open).len();
                let rows = tiles.div_ceil(TILES_ACROSS) as f32;
                let access = if self.access_open && !s.quick.access.is_empty() { 26.0 + s.quick.access.len() as f32 * LINE } else { 0.0 };
                let awake = if self.awake_open && s.awake.offered { 26.0 + awake_ways(&s.awake).len() as f32 * LINE } else { 0.0 };
                let bright = if s.brightness.is_some() { 38.0 } else { 0.0 };
                (440.0, 28.0 + rows * (TILE_H + TILE_GAP) + access + awake + 40.0 + bright + 8.0 + LINE + PADDING)
            }
            None => (0.0, 0.0),
        }
    }

    /// Where the panel's window goes, and where in it the body sits, in DIPs.
    /// (left of the window on screen, the body's rectangle in the window)
    pub fn place(&self, seen: &Seen, screen_w: f32) -> (f32, D2D_RECT_F) {
        let (want_w, want) = self.size(seen);
        let h = if self.height.value > 1.0 { self.height.value } else { want };
        let w = if self.width.value > 1.0 { self.width.value } else { want_w };
        // The window stays put while the body inside it slides.
        let aim = self.aim();
        let left = within(aimed(self.anchor, want_w, screen_w, aim) - CANVAS.0 / 2.0, 4.0, screen_w - CANVAS.0 - 4.0);
        let middle = aimed(if self.slide_x.value > 0.0 { self.slide_x.value } else { self.anchor }, w, screen_w, aim);
        let x = within(middle - w / 2.0 - left, 6.0, CANVAS.0.min(screen_w - left) - w - 6.0);
        // It rises out of the bar as a heavy body, on whole device pixels, a pixel past
        // its place at the impact; with reduced motion it's just there.
        let scale = self.origin.map_or(1.0, |o| o.2);
        let drop = if motion::calm() { 0.0 } else { on_pixels((1.0 - self.open.value.min(1.0)) * 22.0, scale) - self.open.impact_px() / scale };
        (left, rect(x, CANVAS.1 - h - 6.0 + drop, w, h))
    }

    /// Where the open panel stands along the screen; menus stay over their part.
    fn aim(&self) -> nightsky_engine::Aim {
        let a = &self.aims;
        match self.kind {
            Some(PanelKind::Quick) => a.quick,
            Some(PanelKind::Links) => a.links,
            Some(PanelKind::Sound) => a.sound,
            Some(PanelKind::Power) => a.power,
            Some(PanelKind::Calendar) => a.calendar,
            Some(PanelKind::Desktops) => a.desktops,
            Some(PanelKind::Tray) => a.tray,
            _ => nightsky_engine::Aim::default(),
        }
    }

    pub fn set_pointer(&mut self, at: Option<(f32, f32)>) {
        if at != self.pointer {
            self.pointer = at;
            self.dirty = true;
        }
    }

    /// A drag on a slider moved; what it now asks for.
    pub fn drag(&mut self, x: f32) -> Option<DockCommand> {
        let (slider, left, width) = self.dragging.clone()?;
        let level = clamp01((x - left) / width);
        if self.dragged.as_ref().is_some_and(|(s, v)| *s == slider && (v - level).abs() < 0.005) {
            return None;
        }
        self.dragged = Some((slider.clone(), level));
        self.dirty = true;
        Some(asks(&slider, level))
    }

    /// The drag ended; true if there was one, so the real level can be read.
    pub fn release(&mut self) -> bool {
        self.released = Some(std::time::Instant::now());
        self.dragging.take().is_some()
    }

    pub fn press_down(&mut self, x: f32, y: f32) -> Option<DockCommand> {
        let hit = self.hits.iter().rev().find(|(r, _)| inside(*r, x, y)).cloned();
        if let Some((spot, hit)) = &hit {
            self.pressed_at(*spot);
            if matches!(hit, Hit::Slide(..)) {
                self.pressed = None;
            }
        }
        if let Some((_, Hit::Slide(slider, left, width))) = hit {
            self.dragging = Some((slider, left, width));
            return self.drag(x);
        }
        None
    }

    /// A click; what it asks of the app.
    pub fn press(&mut self, x: f32, y: f32, button: Button) -> Option<DockCommand> {
        let hit = self.hits.iter().rev().find(|(r, _)| inside(*r, x, y)).map(|(_, h)| h.clone())?;
        self.activate(hit, button)
    }

    /// What a click on `hit` does, whatever clicked it.
    fn activate(&mut self, hit: Hit, button: Button) -> Option<DockCommand> {
        let now = std::time::Instant::now();
        let warned = self.warned.take().is_some_and(|w| !w.over(now));
        let hit = match hit {
            Hit::Warn(command) if warned => Hit::Do(command),
            Hit::Warn(_) => {
                self.warned = Some(Armed::lasting(now, WARNING));
                self.dirty = true;
                return None;
            }
            other => other,
        };
        match hit {
            Hit::Password(ssid) => {
                // The same network again keeps what's typed so far.
                if self.password.as_ref().is_none_or(|(s, _)| *s != ssid) {
                    self.password = Some((ssid, String::new()));
                }
                self.refocus = true;
                self.dirty = true;
                None
            }
            Hit::PasswordField => {
                self.refocus = true;
                None
            }
            Hit::Arm(what) => {
                if self.armed.is_some_and(|(armed, wait)| armed == what && !wait.over(now)) {
                    self.close();
                    return Some(DockCommand::Power(what));
                }
                self.armed = Some((what, Armed::lasting(now, WARNING)));
                self.dirty = true;
                None
            }
            Hit::NotesPage => {
                self.notes_page += 1;
                self.dirty = true;
                None
            }
            Hit::CalStep(by) => {
                self.calendar.step(by);
                self.dirty = true;
                None
            }
            Hit::DeskRename(id) => {
                // A desktop with no name of its own starts empty, so it keeps
                // Windows' numbering unless you type one.
                let name = self.desk_name.iter().find(|(d, ..)| *d == id).filter(|(_, _, named)| *named).map(|(_, n, _)| n.clone()).unwrap_or_default();
                self.renaming = Some((id, name));
                self.refocus = true;
                self.dirty = true;
                None
            }
            Hit::DeskClose(id) => {
                // One with windows asks first: they'll move to the desktop beside it.
                let has = self.desk_windows.iter().any(|(d, n)| *d == id && *n > 0);
                if has && !self.desk_armed.is_some_and(|(at, wait)| at == id && !wait.over(now)) {
                    self.desk_armed = Some((id, Armed::lasting(now, WARNING)));
                    self.dirty = true;
                    return None;
                }
                self.desk_armed = None;
                Some(DockCommand::Desk(DeskAsk::Close(id)))
            }
            Hit::CalZoom => {
                let out = if self.calendar.zoom == Zoom::Days { Zoom::Months } else { Zoom::Years };
                self.calendar.zoomed(out);
                self.dirty = true;
                None
            }
            Hit::CalPick(year, month) => {
                let (_, shown) = self.calendar.view;
                if month == 0 {
                    // A year: its months.
                    self.calendar.view = (year, shown);
                    self.calendar.zoomed(Zoom::Months);
                } else if self.calendar.zoom == Zoom::Days {
                    // A day of the month either side: on to that month.
                    let (vy, vm) = self.calendar.view;
                    let by = (year * 12 + month as i32) - (vy * 12 + vm as i32);
                    self.calendar.step(by);
                } else {
                    self.calendar.view = (year, month);
                    self.calendar.zoomed(Zoom::Days);
                }
                self.dirty = true;
                None
            }
            Hit::CalToday => {
                let (y, m, _) = today();
                self.calendar.view = (y, m);
                self.calendar.zoomed(Zoom::Days);
                self.dirty = true;
                None
            }
            Hit::Menu(key) => {
                self.open_it(PanelKind::App(key), self.anchor);
                None
            }
            Hit::Desktops => {
                self.open_it(PanelKind::Desktops, self.anchor);
                None
            }
            Hit::OpenPanel(kind) => {
                // What that panel wants read as it opens: networks for Links.
                let wants = match kind {
                    PanelKind::Links => Some(DockCommand::Refresh(true)),
                    PanelKind::Power => Some(DockCommand::WantBrightness),
                    _ => None,
                };
                self.open_it(kind, self.anchor);
                wants
            }
            Hit::AccessMore => {
                self.access_open = !self.access_open;
                self.awake_open = false;
                self.dirty = true;
                None
            }
            Hit::AwakeMore => {
                self.awake_open = !self.awake_open;
                self.access_open = false;
                self.dirty = true;
                None
            }
            Hit::Slide(..) | Hit::Warn(_) => None,
            Hit::Do(DockCommand::Tray { owner, .. }) if owner == self.own_icon && button == Button::Right => {
                self.open_it(PanelKind::NightSky, self.anchor);
                None
            }
            Hit::Do(command) => {
                // Switches stay open to show their new state; anything else is done with it.
                let stays = matches!(
                    command,
                    DockCommand::Desk(DeskAsk::Rename(..) | DeskAsk::Reorder(..) | DeskAsk::Close(_) | DeskAsk::New) | DockCommand::NightSky("autostart") | DockCommand::Wifi(_) | DockCommand::Bluetooth(_) | DockCommand::Quick(..) | DockCommand::Awake(_) | DockCommand::Pair(..) | DockCommand::Repair(_) | DockCommand::Mute | DockCommand::Output(_) | DockCommand::CloseWindow(_) | DockCommand::AppMute(_) | DockCommand::Mic | DockCommand::Join(..) | DockCommand::Leave | DockCommand::Dismiss(_) | DockCommand::Refresh(_)
                );
                match command {
                    DockCommand::Wifi(on) => self.asked[0] = Some((on, std::time::Instant::now())),
                    DockCommand::Bluetooth(on) => self.asked[1] = Some((on, std::time::Instant::now())),
                    DockCommand::Refresh(true) => self.searching = Some(now),
                    DockCommand::Quick(toggle, on) => {
                        self.quick_asked.retain(|(t, ..)| *t != toggle);
                        self.quick_asked.push((toggle, on, now));
                    }
                    _ => {}
                }
                if matches!(command, DockCommand::Join(_, Some(_))) {
                    self.password = None;
                }
                // Cleared, a notification slides out; Clear all sends them one after another.
                match command {
                    DockCommand::Dismiss(Some(id)) => self.clearing.push((id, now)),
                    DockCommand::Dismiss(None) => self.clear_all = Some(now),
                    _ => {}
                }
                let command = match (command, button) {
                    (DockCommand::Tray { owner, id, .. }, Button::Right) => DockCommand::Tray { owner, id, click: Click::Right },
                    // A second click on the same icon in time is a double-click,
                    // which apps open their window on.
                    (DockCommand::Tray { owner, id, .. }, Button::Left) => {
                        if self.tray_click.take().is_some_and(|(o, i, wait)| o == owner && i == id && !wait.over(now)) {
                            DockCommand::Tray { owner, id, click: Click::Double }
                        } else {
                            self.tray_click = Some((owner, id, Armed::lasting(now, double_click_time())));
                            DockCommand::Tray { owner, id, click: Click::Left }
                        }
                    }
                    // A middle click on a window closes it, as on the taskbar,
                    // and a right-click opens its own menu.
                    (DockCommand::Focus(hwnd), Button::Middle) => DockCommand::CloseWindow(hwnd),
                    (DockCommand::Focus(hwnd), Button::Right) => DockCommand::WindowMenu(hwnd, None),
                    (c, _) => c,
                };
                // An app's menu opens over the tray, as the taskbar's does: the
                // tray stays behind it, and goes with a click on the menu or
                // anywhere else. Escape puts the menu away and leaves the tray.
                let menu = matches!(command, DockCommand::Tray { click: Click::Right, .. });
                // After one click the tray waits for a second, as the taskbar
                // does, then goes by itself.
                let waiting = matches!(command, DockCommand::Tray { click: Click::Left, .. });
                if !stays && !menu && !waiting {
                    self.close();
                }
                Some(command)
            }
        }
    }

    fn pressed_at(&mut self, spot: D2D_RECT_F) {
        self.pressed = Some((spot, std::time::Instant::now()));
        self.dirty = true;
    }

    /// The dial takes the panel: the highlight comes up on what's in it.
    pub fn nav_start(&mut self) {
        self.cursor.start();
        self.dirty = true;
    }

    /// The dial lets go of the panel, which stays as it is.
    pub fn nav_stop(&mut self) {
        self.cursor.stop();
        self.dragged = None;
        self.focus = None;
        self.dirty = true;
    }

    /// A slider's level as it stands: what the knob has set, else what's true.
    fn level_of(&self, slider: &Slider, seen: &Seen) -> f32 {
        if let Some((_, level)) = self.dragged.as_ref().filter(|(s, _)| s == slider) {
            return *level;
        }
        match slider {
            Slider::Volume => seen.status.volume,
            Slider::Brightness => seen.status.brightness.unwrap_or(0) as f32 / 100.0,
            Slider::App(exe) => seen.status.apps.iter().find(|a| a.exe == *exe).map_or(0.0, |a| a.level),
        }
    }

    /// One notch of the knob; what it asks of the app. Moving the highlight, or
    /// locked on a slider, changing it: never both, and nothing else changes a value.
    pub fn nav_turn(&mut self, right: bool, seen: &Seen, now: std::time::Instant) -> Option<DockCommand> {
        if self.password.is_some() {
            return None;
        }
        self.dirty = true;
        // As on the island: a turn takes back what's waiting for a second click.
        if self.warned.take().is_some() || self.armed.take().is_some() {
            return None;
        }
        match self.cursor.turn(right, self.hits.len()) {
            Turned::Adjust(right) => {
                // Locked on the calendar's arrows, each notch is a month (or a year).
                if let (_, Hit::CalStep(_)) = self.hits.get(self.cursor.at()?)? {
                    self.calendar.step(if right { 1 } else { -1 });
                    return None;
                }
                let (_, Hit::Slide(slider, ..)) = self.hits.get(self.cursor.at()?)?.clone() else { return None };
                let gap = self.turned.replace(now).map(|at| now.saturating_duration_since(at));
                let level = nav::nudge(self.level_of(&slider, seen), right, nav::step(gap));
                self.dragged = Some((slider.clone(), level));
                Some(asks(&slider, level))
            }
            Turned::Moved | Turned::Nothing => None,
        }
    }

    /// A click on what's highlighted: it's chosen, or a slider locks on or lets go.
    pub fn nav_click(&mut self) -> Option<DockCommand> {
        // Not drawn yet, so what's there is what the last panel left.
        if !self.drawn || self.typing() {
            return None;
        }
        let (spot, hit) = self.hits.get(self.cursor.at()?)?.clone();
        self.pressed_at(spot);
        // The calendar's arrows lock on too: then the knob turns the months.
        if matches!(hit, Hit::CalStep(_)) {
            if self.cursor.locked() {
                self.cursor.unlock();
            } else {
                self.cursor.lock();
            }
            self.dirty = true;
            return None;
        }
        if matches!(hit, Hit::Slide(..)) {
            if self.cursor.locked() {
                return self.nav_unlock();
            }
            self.cursor.lock();
            self.turned = None;
            self.dirty = true;
            return None;
        }
        // The pointer clears a note with a click. The dial can't rest on one to
        // read it, so a click opens it, and it's cleared from there.
        if let (Hit::Do(DockCommand::Dismiss(Some(id))), None) = (&hit, self.reading) {
            self.reading = Some(*id);
            self.back_to = self.cursor.at();
            self.cursor.start();
            self.dirty = true;
            return None;
        }
        self.reading = None;
        // Project Night Sky's own icon has a menu of its own, here for the dial as well.
        let own = matches!(hit, Hit::Do(DockCommand::Tray { owner, .. }) if owner == self.own_icon);
        // Another app's icon is chosen as Enter chooses it on the taskbar,
        // pointing at the icon, not wherever the mouse is.
        if let (false, Hit::Do(DockCommand::Tray { owner, id, .. })) = (own, &hit) {
            let (x, y) = self.on_screen(spot);
            let command = DockCommand::Tray { owner: *owner, id: *id, click: Click::Key(x, y) };
            self.close();
            return Some(command);
        }
        self.activate(hit, if own { Button::Right } else { Button::Left })
    }

    /// The menu key on what's highlighted: the menu a right-click opens there,
    /// for a tray icon or a window; nothing else has one, so nothing happens.
    pub fn nav_menu(&mut self) -> Option<DockCommand> {
        if !self.drawn || self.typing() {
            return None;
        }
        let (spot, hit) = self.hits.get(self.cursor.at()?)?.clone();
        let (x, y) = self.on_screen(spot);
        let command = match hit {
            Hit::Do(DockCommand::Tray { owner, .. }) if owner == self.own_icon => return self.activate(hit, Button::Right),
            Hit::Do(DockCommand::Tray { owner, id, .. }) => DockCommand::Tray { owner, id, click: Click::Menu(x, y) },
            Hit::Do(DockCommand::Focus(hwnd)) => DockCommand::WindowMenu(hwnd, Some((x, y))),
            Hit::Menu(_) => return self.activate(hit, Button::Left),
            _ => return None,
        };
        self.pressed_at(spot);
        self.close();
        Some(command)
    }

    /// Lets go of the slider: the system's own reading takes over.
    fn nav_unlock(&mut self) -> Option<DockCommand> {
        self.cursor.unlock();
        self.released = Some(std::time::Instant::now());
        self.dirty = true;
        Some(DockCommand::Refresh(false))
    }

    /// The top middle key: lets go of what's held, or else the panel goes.
    pub fn nav_back(&mut self) -> Option<DockCommand> {
        if self.cursor.locked() {
            return self.nav_unlock();
        }
        self.dirty = true;
        if self.reading.take().is_some() {
            self.cursor.start_at(self.back_to.take().unwrap_or(0));
            return None;
        }
        if self.password.take().is_some() || self.warned.take().is_some() || self.armed.take().is_some() {
            return None;
        }
        self.close();
        None
    }

    /// Takes a typed character for the Wi-Fi password; what it asks when done.
    pub fn typed(&mut self, c: char) -> Option<DockCommand> {
        if let Some((at, text)) = self.renaming.as_mut() {
            self.dirty = true;
            match c {
                '\r' => {
                    let command = DockCommand::Desk(DeskAsk::Rename(*at, text.trim().to_string()));
                    self.renaming = None;
                    return Some(command);
                }
                '\u{1b}' => self.renaming = None,
                '\u{8}' => {
                    text.pop();
                }
                c if !c.is_control() && text.chars().count() < DESK_NAME => text.push(c),
                _ => {}
            }
            return None;
        }
        let (ssid, text) = self.password.as_mut()?;
        self.dirty = true;
        match c {
            '\r' => {
                let command = DockCommand::Join(ssid.clone(), Some(text.clone()));
                self.password = None;
                Some(command)
            }
            '\u{1b}' => {
                self.password = None;
                None
            }
            '\u{8}' => {
                text.pop();
                None
            }
            c if !c.is_control() => {
                text.push(c);
                None
            }
            _ => None,
        }
    }

    /// Lines up the live pictures of an app's windows.
    pub fn place_thumbs(&mut self, target: HWND, seen: &Seen, scale: f32, screen_w: f32) {
        let Some(PanelKind::Preview(_)) = &self.kind else { return };
        let Some(item) = seen.item else { return };
        // A list has no pictures.
        if item.windows.len() > THUMBS {
            self.clear_thumbs();
            return;
        }
        let (_, r) = self.place(seen, screen_w);
        for (i, (hwnd, _)) in item.windows.iter().take(THUMBS).enumerate() {
            let thumb = match self.thumbs.get(hwnd) {
                Some(t) => *t,
                None => {
                    // SAFETY: both are top-level windows; one that closed just fails.
                    let Ok(thumb) = (unsafe { DwmRegisterThumbnail(target, HWND(*hwnd as *mut _)) }) else { continue };
                    self.thumbs.insert(*hwnd, thumb);
                    thumb
                }
            };
            let cell = rect(r.left + 22.0 + i as f32 * 196.0 + 4.0, r.top + 34.0, 180.0, 118.0);
            // SAFETY: a live thumbnail handle.
            let source = unsafe { DwmQueryThumbnailSourceSize(thumb) }.unwrap_or_default();
            let fit = (180.0 / source.cx.max(1) as f32).min(118.0 / source.cy.max(1) as f32);
            let (w, h) = (source.cx as f32 * fit, source.cy as f32 * fit);
            let (x, y) = (cell.left + (180.0 - w) / 2.0, cell.top + (118.0 - h) / 2.0);
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY | DWM_TNP_OPACITY,
                rcDestination: RECT { left: (x * scale) as i32, top: (y * scale) as i32, right: ((x + w) * scale) as i32, bottom: ((y + h) * scale) as i32 },
                // They fade with the panel, rather than popping in and out.
                opacity: (clamp01(self.open.value * 1.4) * clamp01(self.content_in.value) * 255.0) as u8,
                fVisible: (self.open.value > 0.02).into(),
                fSourceClientAreaOnly: false.into(),
                ..Default::default()
            };
            // SAFETY: the properties are read during the call.
            let _ = unsafe { DwmUpdateThumbnailProperties(thumb, &props) };
        }
    }

    /// The pointer is on `r`, or the dial's highlight is.
    fn lit(&self, r: D2D_RECT_F) -> bool {
        let dial = self.focus.is_some_and(|f| inside(r, (f.left + f.right) / 2.0, (f.top + f.bottom) / 2.0));
        dial || self.pointer.is_some_and(|(x, y)| inside(r, x, y))
    }

    pub fn draw(&mut self, g: &Gfx, seen: &Seen, screen_w: f32, app_art: &dyn Fn(&str) -> Option<Arc<Art>>) {
        g.begin();
        self.dirty = false;
        // A list can change under the highlight: it stays on what it was on.
        let before = self.cursor.at().and_then(|at| self.hits.get(at)).cloned();
        self.focus = before.as_ref().filter(|_| !self.fresh).map(|(r, _)| *r);
        self.hits.clear();
        if let Some(glass) = &g.glass {
            glass.clear();
        }
        let Some(kind) = self.kind.clone() else { return };
        // It grows as a list fills in, rather than jumping; it opens at full size.
        let (want_w, want) = self.size(seen);
        if self.fresh {
            self.height.snap(want);
            self.width.snap(want_w);
            self.fresh = false;
        }
        self.height.to(want);
        self.width.to(want_w);
        let tk = g.theme.clone();
        let body_a = clamp01(self.open.value * 1.4);
        let a = body_a * clamp01(self.content_in.value);
        for (_, _, seen) in &mut self.glows {
            *seen = false;
        }
        for (_, _, seen) in &mut self.rows {
            *seen = false;
        }
        let shape = tk.island_form;
        let (_, r) = self.place(seen, screen_w);
        let flip = r.top + r.bottom;
        g.transform(Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: -1.0, M31: 0.0, M32: flip });
        form::body_flipped(g, shape, r, flip, body_a);
        g.transform(Matrix3x2::identity());
        let inner = form::well_rect(shape, r);
        let well = D2D_RECT_F { left: inner.left + 10.0, top: flip - inner.bottom + 10.0, right: inner.right - 10.0, bottom: flip - inner.top - 8.0 };
        self.well_at = (well.left, well.top);
        self.cal_area = None;
        self.notes_area = None;
        // What's in it stays in it while it grows.
        g.push_clip(r);
        match kind {
            PanelKind::Tray => self.tray(g, &tk, seen, well, a),
            PanelKind::Links => self.links(g, &tk, seen.status, well, a),
            PanelKind::Sound => self.sound(g, &tk, seen.status, well, a, app_art),
            PanelKind::Power => self.power(g, &tk, seen.status, well, a),
            PanelKind::Calendar => self.calendar(g, &tk, seen.status, well, a),
            PanelKind::Preview(_) => self.preview(g, &tk, seen.item, well, a),
            PanelKind::App(_) => self.app_menu(g, &tk, seen.item, &seen.status.desks, well, a),
            PanelKind::Bar => self.bar_menu(g, &tk, well, a),
            PanelKind::Desktops => self.desktops(g, &tk, seen.status, well, a, app_art),
            PanelKind::NightSky => self.nightsky_menu(g, &tk, &seen.status.nightsky, well, a),
            PanelKind::Quick => self.quick(g, &tk, seen.status, well, a),
            PanelKind::Wallpaper => self.wall_menu(g, &tk, &seen.status.wall, well, a),
        }
        g.pop_clip();
        let a = body_a;
        // What the pointer left fades back; rows no longer there are forgotten.
        for (_, glow, seen) in &mut self.glows {
            if !*seen {
                glow.to(0.0);
            }
        }
        self.rows.retain(|(_, _, seen)| *seen);
        // Blast doors part as it opens, and meet as it shuts.
        if tk.island_doors && !motion::calm() && !matches!(self.kind, Some(PanelKind::Preview(_))) {
            // The same doors as the island's, riding the panel's own move: they
            // part as its Heavy open, their impact lighting the edges as it
            // lands, and meet as its Heavy close.
            let closed = 1.0 - clamp01(self.open.value);
            g.transform(Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: -1.0, M31: 0.0, M32: flip });
            form::doors(g, shape, r, closed, self.open.light(), a);
            g.transform(Matrix3x2::identity());
        }
        let found = before.and_then(|(_, hit)| self.hits.iter().position(|(_, h)| *h == hit));
        self.cursor.follow(found, self.hits.len());
        // A press shows at once and its light decays, whatever it was on and
        // whatever pressed it.
        if let Some((spot, at)) = self.pressed {
            let left = mass::light(press_ms(at));
            if left > 0.0 {
                g.fill_round(spot, 0.0, tk.signal, 0.22 * left * a);
            } else {
                self.pressed = None;
            }
        }
        // The dial's highlight glides to what it's on.
        match self.cursor.at().and_then(|at| self.hits.get(at)).map(|(r, _)| *r) {
            Some(spot) => {
                let to = [spot.left, spot.top, spot.right - spot.left, spot.bottom - spot.top];
                for (m, v) in self.marked.iter_mut().zip(to) {
                    if self.marked_a.value < 0.05 {
                        m.snap(v);
                    }
                    m.to(v);
                }
                self.marked_a.to(1.0);
            }
            None => self.marked_a.to(0.0),
        }
        let shown = clamp01(self.marked_a.value);
        if shown > 0.01 {
            let [x, y, w, h] = self.marked.map(|m| m.value);
            dial_mark(g, rect(x, y, w, h), self.cursor.locked(), a * shown);
        }
        self.drawn = true;
    }

    /// The virtual desktops, one card each: a click goes there, the name can
    /// be typed over, the arrows move it up or down, the cross closes it.
    fn desktops(&mut self, g: &Gfx, tk: &Theme, s: &DockStatus, well: D2D_RECT_F, a: f32, art: &dyn Fn(&str) -> Option<Arc<Art>>) {
        use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER;
        self.heading(g, tk, well, "DESKTOPS", "空間", a);
        let d = &s.desks;
        let id_of = |i: usize| d.ids.get(i).copied().unwrap_or(i as u128);
        self.desk_windows = (0..d.names.len()).map(|i| (id_of(i), d.windows.get(i).copied().unwrap_or(0))).collect();
        self.desk_name = d.names.iter().enumerate().map(|(i, n)| (id_of(i), n.clone(), d.named.get(i).copied().unwrap_or(true))).collect();
        let w = well.right - well.left;
        let now = std::time::Instant::now();
        if self.desk_armed.is_some_and(|(_, wait)| wait.over(now)) {
            self.desk_armed = None;
        }
        // A desktop closed elsewhere takes its waiting close, or its name being typed, with it.
        if self.desk_armed.is_some_and(|(id, _)| !d.ids.contains(&id)) {
            self.desk_armed = None;
        }
        if self.renaming.as_ref().is_some_and(|(id, _)| !d.ids.contains(id)) {
            self.renaming = None;
        }
        let (first, fits) = self.desk_room(s);
        self.desk_first = first;
        let mut y = well.top + 26.0;
        for (i, name) in d.names.iter().enumerate().skip(first).take(fits) {
            let id = id_of(i);
            let cy = self.row_y(format!("desk:{id}"), y);
            let card = rect(well.left, cy, w, CARD - 6.0);
            let here = i == d.current;
            let lit = self.glow(card);
            // The card's own click goes first: the name, close and arrows on it,
            // pushed after, are found before it.
            self.hits.push((card, Hit::Do(DockCommand::Desk(DeskAsk::Go(id)))));
            if let Some(plate) = g.polygon(&cut_box(card)) {
                g.fill(&plate, if here { tk.hot_shade } else { tk.raise }, a);
                g.stroke(&plate, if here { tk.hot_line } else { mix(tk.line_strong, tk.ink, lit) }, a, 1.0);
            }
            // Its number, the light on the one you're on.
            let number = rect(card.left + 8.0, card.top + 8.0, 22.0, 22.0);
            g.fill_round(number, 0.0, if here { tk.signal } else { tk.ink }, if here { a } else { 0.08 * a });
            g.text(&(i + 1).to_string(), &g.fonts.tag, number, if here { tk.on_accent } else { tk.soft }, a, DWRITE_TEXT_ALIGNMENT_CENTER);
            // The name, or the box it's being typed into.
            let name_r = rect(card.left + 38.0, card.top + 4.0, w - 150.0, 24.0);
            match self.renaming.as_ref().filter(|(at, _)| *at == id) {
                Some((_, text)) => {
                    if let Some(field) = g.polygon(&cut_box(name_r)) {
                        g.fill(&field, tk.screen, a);
                        g.stroke(&field, tk.signal, a, 1.0);
                    }
                    let shown = if text.is_empty() { "Type a name, then Enter".to_string() } else { format!("{text}▏") };
                    g.left(&shown, &g.fonts.small, rect(name_r.left + 8.0, name_r.top, name_r.right - name_r.left - 12.0, 24.0), if text.is_empty() { tk.soft } else { tk.ink }, a);
                    self.hits.push((name_r, Hit::PasswordField));
                }
                None => {
                    g.left(name, &g.fonts.small, rect(name_r.left + 2.0, name_r.top, name_r.right - name_r.left, 24.0), tk.ink, a);
                    if d.full {
                        self.hits.push((name_r, Hit::DeskRename(id)));
                    }
                }
            }
            // What's open on it: the apps' icons, and how many windows.
            let mut ix = card.left + 40.0;
            for key in d.apps.get(i).into_iter().flatten().take(8) {
                let spot = rect(ix, card.top + 30.0, 16.0, 16.0);
                if let Some(p) = art(key) {
                    if let Some(b) = self.bitmaps.of(g, &p) {
                        fitted(g, &b, p.width, p.height, spot, a * self.bitmaps.fade_of(g, &p));
                    }
                }
                ix += 20.0;
            }
            let windows = d.windows.get(i).copied().unwrap_or(0);
            let count = match windows {
                0 => "Empty".to_string(),
                1 => "1 window".to_string(),
                n => format!("{n} windows"),
            };
            g.left(&count, &g.fonts.tiny, rect(ix + 4.0, card.top + 28.0, 120.0, 20.0), tk.soft, a);
            // On the right: up, down, close; a close waiting for its second click says why.
            if let Some((_, wait)) = self.desk_armed.filter(|(at, _)| *at == id) {
                let to = d.names.get(nightsky_win::desktops::heir(i)).cloned().unwrap_or_default();
                let words = rect(card.right - 210.0, card.top + 6.0, 200.0, 20.0);
                g.text(&format!("Click again · windows go to {to}"), &g.fonts.tiny, words, tk.hot_ink, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
                wait.bar(g, card.left + 8.0, card.bottom - 4.0, w - 16.0, 2.0, now, a);
            }
            let mut bx = card.right - 30.0;
            // Without the shell's interface only the one you're on can be closed.
            if d.names.len() > 1 && (d.full || here) {
                let close = rect(bx, card.top + 26.0, 24.0, 22.0);
                let lit_x = self.glow(close);
                g.icon("x", (close.left + close.right) / 2.0, (close.top + close.bottom) / 2.0, 11.0, mix(tk.soft, tk.ink, lit_x), a * (0.35 + 0.65 * lit.max(lit_x)));
                self.hits.push((close, Hit::DeskClose(id)));
                bx -= 26.0;
            }
            if d.full {
                for (icon, to) in [("chevron_down", i + 1), ("chevron_up", i.wrapping_sub(1))] {
                    if to < d.names.len() {
                        let arrow = rect(bx, card.top + 26.0, 24.0, 22.0);
                        let lit_a = self.glow(arrow);
                        g.icon(icon, (arrow.left + arrow.right) / 2.0, (arrow.top + arrow.bottom) / 2.0, 11.0, mix(tk.soft, tk.ink, lit_a), a * (0.35 + 0.65 * lit.max(lit_a)));
                        self.hits.push((arrow, Hit::Do(DockCommand::Desk(DeskAsk::Reorder(id, to)))));
                    }
                    bx -= 26.0;
                }
            }
            y += CARD;
        }
        // More above or below: a line saying how many, which the wheel scrolls to.
        let (above, below) = (first, d.names.len().saturating_sub(first + fits));
        if above + below > 0 {
            let words = match (above, below) {
                (0, b) => format!("{b} more below · scroll"),
                (a, 0) => format!("{a} more above · scroll"),
                (a, b) => format!("{a} above · {b} below · scroll"),
            };
            g.text(&words, &g.fonts.tiny, rect(well.left, well.top + 4.0, w - 4.0, 16.0), tk.soft, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
        }
        self.row(g, tk, rect(well.left, y, w, ROW), "add", "New desktop", "Win+Ctrl+D", Hit::Do(DockCommand::Desk(DeskAsk::New)), a);
        y += ROW;
        if self.renaming.is_some() {
            g.wrapped(typing_hint(s), &g.fonts.tiny, rect(well.left + 2.0, y + 2.0, w - 4.0, HINT - 6.0), tk.soft, a);
            y += HINT;
        }
        if !d.full {
            status_line(g, Line::Failed, "This Windows only lets Project Night Sky switch, add, and close the desktop you're on", rect(well.left + 6.0, y + 4.0, w - 12.0, 32.0), a);
        }
    }

    fn heading(&self, g: &Gfx, tk: &Theme, well: D2D_RECT_F, code: &str, kana: &str, a: f32) {
        g.fill_round(rect(well.left, well.top + 5.0, 3.0, 10.0), 0.0, tk.signal, a);
        g.left(code, &g.fonts.tag, rect(well.left + 9.0, well.top, 220.0, 20.0), tk.soft, a);
        if tk.kanji {
            g.text(kana, &g.fonts.kana, rect(well.left, well.top, well.right - well.left, 20.0), tk.dim, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
        }
    }

    /// A line you can click: an icon, words, and optionally what's on the right.
    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, g: &Gfx, tk: &Theme, r: D2D_RECT_F, icon: &str, label: &str, value: &str, hit: Hit, a: f32) {
        let lit = self.glow(r);
        if lit > 0.01 {
            g.fill_round(r, 0.0, tk.ink, 0.08 * a * lit);
            let tall = (r.bottom - r.top - 8.0) * lit;
            g.fill_round(rect(r.left, (r.top + r.bottom - tall) / 2.0, 2.0, tall), 0.0, tk.signal, a * lit);
        }
        g.icon(icon, r.left + 18.0, (r.top + r.bottom) / 2.0, 16.0, tk.soft, a);
        let room = if value.is_empty() { 46.0 } else { 124.0 };
        g.left(label, &g.fonts.small, rect(r.left + 38.0, r.top, r.right - r.left - room, r.bottom - r.top), tk.ink, a);
        if !value.is_empty() {
            g.text(value, &g.fonts.tiny, rect(r.left, r.top, r.right - r.left - 8.0, r.bottom - r.top), tk.soft, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
        }
        self.hits.push((r, hit));
    }

    /// A paired device. One that makes sound has a Connect button, and shows
    /// Disconnect when you're over it; while it's working the line says so.
    /// Anything else (the dial, a keyboard) connects by itself, so it only reports.
    fn paired_row(&mut self, g: &Gfx, tk: &Theme, r: D2D_RECT_F, device: &Paired, link: Option<&LinkLine>, a: f32) {
        use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING;
        let (cy, hover) = ((r.top + r.bottom) / 2.0, self.lit(r) && device.audio);
        let busy = link.is_some_and(|l| l.busy);
        let lit = if device.audio && !busy { self.glow(r) } else { 0.0 };
        Self::shade(g, tk, r, lit, 0.08, a);
        let icon = if device.audio { "headphones" } else { "bluetooth" };
        g.icon(icon, r.left + 18.0, cy, 16.0, if device.connected { tk.signal } else { tk.soft }, a);
        g.left(&device.name, &g.fonts.small, rect(r.left + 38.0, r.top, r.right - r.left - 140.0, LINE), tk.ink, a);
        let words = rect(r.left, r.top, r.right - r.left - 8.0, LINE);
        if let Some(line) = link.filter(|l| l.busy) {
            g.text(&line.words, &g.fonts.tiny, words, tk.ink, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
            return;
        }
        if !device.audio || (device.connected && !hover) {
            g.text(if device.connected { "Connected" } else { "Not connected" }, &g.fonts.tiny, words, tk.soft, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
        } else {
            let button = rect(r.right - 92.0, cy - 12.0, 86.0, 24.0);
            if let Some(plate) = g.polygon(&cut_box(button)) {
                if device.connected {
                    g.stroke(&plate, tk.signal, a, 1.0);
                } else {
                    g.fill(&plate, tk.accent, if hover { a } else { 0.88 * a });
                }
            }
            g.center(if device.connected { "Disconnect" } else { "Connect" }, &g.fonts.tiny, button, if device.connected { tk.ink } else { tk.on_accent }, a);
        }
        if device.audio {
            self.hits.push((r, Hit::Do(DockCommand::Pair(device.name.clone(), !device.connected))));
        }
    }

    /// A heading with a switch on its right, which says ON or OFF in words as
    /// well as by where the knob is. The whole line takes the click.
    #[allow(clippy::too_many_arguments)]
    fn switch_line(&mut self, g: &Gfx, tk: &Theme, y: f32, well: D2D_RECT_F, code: &str, which: usize, truth: bool, click: Hit, a: f32) {
        use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING;
        let line = rect(well.left, y, well.right - well.left, 30.0);
        if self.asked[which].is_some_and(|(want, _)| want == truth) {
            self.asked[which] = None;
        }
        let on = self.asked[which].map_or(truth, |(want, _)| want);
        let warning = self.warned.filter(|_| matches!(click, Hit::Warn(_)));
        let lit = self.glow(line);
        if warning.is_some() {
            g.fill_round(line, 0.0, tk.hot_shade, a);
        } else {
            Self::shade(g, tk, line, lit, 0.06, a);
        }
        g.fill_round(rect(line.left, y + 10.0, 3.0, 10.0), 0.0, if warning.is_some() { tk.hot_line } else { tk.signal }, a);
        if let Some(wait) = warning {
            g.left("Dial will drop. Click again.", &g.fonts.small, rect(line.left + 9.0, y, line.right - line.left - 80.0, 30.0), tk.hot_ink, a);
            wait.bar(g, line.left + 9.0, y + 26.0, line.right - line.left - 86.0, 2.0, std::time::Instant::now(), a);
        } else {
            g.left(code, &g.fonts.tag, rect(line.left + 9.0, y, 160.0, 30.0), tk.soft, a);
        }
        let (w, h, knob_w) = (66.0, 24.0, 22.0);
        let box_ = rect(line.right - w - 2.0, y + 3.0, w, h);
        // Just opened, it shows where it is; after that it crosses over.
        if !self.drawn {
            self.knobs[which].snap(if on { 1.0 } else { 0.0 });
        }
        self.knobs[which].to(if on { 1.0 } else { 0.0 });
        // The knob a Detent: a little past its side, and back.
        let past = self.knobs[which].value;
        let travel = clamp01(past);
        if let Some(plate) = g.polygon(&cut_box(box_)) {
            g.fill(&plate, tk.raise, a);
            g.fill(&plate, tk.accent, travel * a);
            g.stroke(&plate, mix(tk.line_strong, tk.accent, travel), a, 1.0);
        }
        // The word sits where the knob isn't.
        g.left("ON", &g.fonts.tag, rect(box_.left + 10.0, box_.top, w - knob_w, h), tk.on_accent, travel * a);
        g.text("OFF", &g.fonts.tag, rect(box_.left, box_.top, w - 9.0, h), tk.soft, (1.0 - travel) * a, DWRITE_TEXT_ALIGNMENT_TRAILING);
        let knob = rect(on_pixels(box_.left + 2.0 + past * (w - knob_w - 4.0), g.scale), box_.top + 2.0, knob_w, h - 4.0);
        g.fill_round(knob, 0.0, mix(tk.soft, tk.on_accent, travel), a);
        self.hits.push((line, click));
    }

    #[allow(clippy::too_many_arguments)]
    fn slider(&mut self, g: &Gfx, tk: &Theme, y: f32, left: f32, width: f32, level: f32, muted: bool, slider: Slider, a: f32) {
        // Let go of, it holds what you set until Windows says the same, or a moment passes.
        let held = self.dragging.as_ref().is_some_and(|(s, ..)| *s == slider);
        if !held && self.dragged.as_ref().is_some_and(|(s, v)| *s == slider && ((v - level).abs() < 0.011 || self.released.is_some_and(|t| t.elapsed() > HOLD))) {
            self.dragged = None;
        }
        let want = self.dragged.as_ref().filter(|(s, _)| *s == slider).map_or(level, |(_, v)| *v);
        // Under the pointer it follows exactly; otherwise it glides there.
        let shown = match self.levels.iter_mut().find(|(s, _)| *s == slider) {
            Some((_, l)) => {
                if held || !self.drawn {
                    l.snap(want);
                } else {
                    l.to(want);
                }
                clamp01(l.value)
            }
            None => {
                self.levels.push((slider.clone(), Spring::mass(want, Class::Light)));
                want
            }
        };
        form::meter(g, tk.island_form, left, y + 9.0, width, 14.0, shown, 0.0, if muted { tk.dim } else { tk.signal }, a);
        g.text(&format!("{:.0}", shown * 100.0), &g.fonts.mono, rect(left + width, y, 40.0, 32.0), tk.ink, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
        self.hits.push((rect(left - 4.0, y, width + 8.0, 32.0), Hit::Slide(slider, left, width)));
    }

    /// An icon that does something, with a slider beside it.
    #[allow(clippy::too_many_arguments)]
    fn spot(&mut self, g: &Gfx, tk: &Theme, x: f32, y: f32, icon: &str, click: Option<DockCommand>, a: f32) {
        let spot = rect(x, y, 32.0, 32.0);
        if click.is_some() {
            let lit = self.glow(spot);
            Self::shade(g, tk, spot, lit, 0.1, a);
        }
        g.icon(icon, x + 16.0, y + 16.0, 16.0, tk.ink, a);
        if let Some(click) = click {
            self.hits.push((spot, Hit::Do(click)));
        }
    }

    fn tray(&mut self, g: &Gfx, tk: &Theme, seen: &Seen, well: D2D_RECT_F, a: f32) {
        self.own_icon = seen.status.nightsky.icon;
        self.heading(g, tk, well, "HIDDEN ICONS", "常駐", a);
        let top = well.top + 28.0;
        if seen.tray.is_empty() {
            status_line(g, Line::Empty, "Nothing here yet", rect(well.left + 6.0, top, 200.0, 24.0), a);
        }
        let cols = seen.tray.len().clamp(1, 6) as f32;
        let left = well.left + (well.right - well.left - cols * TRAY_CELL + 2.0) / 2.0;
        for (i, item) in seen.tray.iter().enumerate() {
            let cell = rect(left + (i % 6) as f32 * TRAY_CELL, top + (i / 6) as f32 * TRAY_CELL, 44.0, 44.0);
            let lit = self.glow(cell);
            if lit > 0.01 {
                if let Some(plate) = g.polygon(&cut_box(cell)) {
                    g.fill(&plate, tk.ink, 0.1 * a * lit);
                }
            }
            if self.lit(cell) {
                // An app that draws its own popup has been told the pointer's here.
                if item.shows_tip {
                    let tip = item.tip.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" · ");
                    g.left(&tip, &g.fonts.tiny, rect(well.left + 6.0, well.bottom - 16.0, well.right - well.left - 12.0, 16.0), tk.soft, a);
                }
            }
            if let Some(bitmap) = self.bitmaps.of(g, &item.art) {
                fitted(g, &bitmap, item.art.width, item.art.height, rect(cell.left + 12.0, cell.top + 12.0, 20.0, 20.0), a * self.bitmaps.fade_of(g, &item.art));
            }
            self.hits.push((cell, Hit::Do(DockCommand::Tray { owner: item.owner, id: item.id, click: Click::Left })));
        }
    }

    fn links(&mut self, g: &Gfx, tk: &Theme, s: &DockStatus, well: D2D_RECT_F, a: f32) {
        let w = well.right - well.left;
        let mut y = well.top;
        if s.wifi_on.is_some() {
            let on = s.wifi_on == Some(true);
            self.switch_line(g, tk, y, well, "WI-FI", 0, on, Hit::Do(DockCommand::Wifi(!on)), a);
            y += 32.0;
            let list = y;
            if on {
                self.held[0] = self.held[0].max(s.networks.len().clamp(1, self.list_room(s).0));
            }
            if !on || !s.networks.is_empty() {
                self.searching = None;
            }
            if on && s.networks.is_empty() {
                let r = rect(well.left, y, w, LINE);
                if let Some(since) = self.searching {
                    spinner(g, tk, r.left + 17.0, (r.top + r.bottom) / 2.0, since, a);
                    status_line(g, Line::Empty, "Looking for networks", rect(r.left + 32.0, r.top, w - 32.0, LINE), a);
                } else if s.location_off {
                    self.row(g, tk, r, "wifi0", "Windows' Location is off", "Turn on to list", Hit::Do(DockCommand::LocationPage), a);
                } else {
                    self.row(g, tk, r, "refresh", "No networks found", "Look again", Hit::Do(DockCommand::Refresh(true)), a);
                }
            }
            if !on && self.held[0] > 0 {
                status_line(g, Line::Empty, "Wi-Fi is off", rect(well.left + 8.0, y, w, LINE), a);
            }
            if on {
                for n in s.networks.iter().take(self.list_room(s).0) {
                    // A network moving up or down the list glides there.
                    let r = rect(well.left, self.row_y(format!("net:{}", n.ssid), y), w, LINE);
                    let value = if n.connected && self.lit(r) { "Disconnect" } else if n.connected { "Connected" } else if n.saved { "Saved" } else if n.enterprise() { "Sign in" } else if n.secured { "Password" } else { "Open" };
                    let hit = if n.connected {
                        Hit::Do(DockCommand::Leave)
                    } else if n.saved || !n.secured || n.enterprise() {
                        // An account sign-in is Windows' own to ask for.
                        Hit::Do(DockCommand::Join(n.ssid.clone(), None))
                    } else {
                        Hit::Password(n.ssid.clone())
                    };
                    self.row(g, tk, r, signal_icon(n.quality), &n.ssid, value, hit, a);
                    y += LINE;
                }
            }
            y = list + self.held[0] as f32 * LINE;
            if let Some((ssid, text)) = self.password.clone() {
                let field = rect(well.left, y + 4.0, w - 70.0, 36.0);
                if let Some(plate) = g.polygon(&cut_box(field)) {
                    g.fill(&plate, tk.raise, a);
                    g.stroke(&plate, tk.signal, a, 1.0);
                }
                let shown = if text.is_empty() { format!("Password for {ssid}") } else { "•".repeat(text.chars().count()) };
                g.left(&shown, &g.fonts.small, rect(field.left + 12.0, field.top, field.right - field.left - 24.0, 36.0), if text.is_empty() { tk.soft } else { tk.ink }, a);
                self.hits.push((field, Hit::PasswordField));
                // Enter joins too; this is for the pointer.
                let join = rect(field.right + 6.0, field.top, 64.0, 36.0);
                if let Some(plate) = g.polygon(&cut_box(join)) {
                    g.fill(&plate, tk.accent, a * if text.is_empty() { 0.4 } else { 1.0 });
                }
                g.center("Join", &g.fonts.small, join, tk.on_accent, a);
                if !text.is_empty() {
                    self.hits.push((join, Hit::Do(DockCommand::Join(ssid.clone(), Some(text.clone())))));
                }
                g.wrapped(typing_hint(s), &g.fonts.tiny, rect(field.left + 2.0, field.bottom + 2.0, w - 4.0, HINT - 6.0), tk.soft, a);
                y += 44.0 + HINT;
            }
        }
        if s.bluetooth_on.is_some() {
            let on = s.bluetooth_on == Some(true);
            y += 6.0;
            g.line((well.left, y), (well.right, y), tk.line_strong, a, 1.0);
            y += 4.0;
            let click = DockCommand::Bluetooth(!on);
            let click = if on && s.dial { Hit::Warn(click) } else { Hit::Do(click) };
            self.switch_line(g, tk, y, well, "BLUETOOTH", 1, on, click, a);
            y += 32.0;
            if on {
                self.held[1] = self.held[1].max(s.paired.len().clamp(1, self.list_room(s).1));
            }
            if !on && self.held[1] > 0 {
                let why = if s.uses_dial { "Bluetooth is off. The dial needs it." } else { "Bluetooth is off" };
                status_line(g, Line::Empty, why, rect(well.left + 8.0, y, w, LINE), a);
            }
            if on {
                if s.paired.is_empty() {
                    status_line(g, Line::Empty, "Nothing paired", rect(well.left + 8.0, y, w, LINE), a);
                }
                for device in s.paired.iter().take(self.list_room(s).1) {
                    let at = self.row_y(format!("bt:{}", device.name), y);
                    self.paired_row(g, tk, rect(well.left, at, w, LINE), device, link_of(s, &device.name), a);
                    y += LINE;
                }
            }
        }
    }

    fn sound(&mut self, g: &Gfx, tk: &Theme, s: &DockStatus, well: D2D_RECT_F, a: f32, art: &dyn Fn(&str) -> Option<Arc<Art>>) {
        self.heading(g, tk, well, "SOUND", "音響", a);
        let w = well.right - well.left;
        let mut y = well.top + 24.0;
        self.spot(g, tk, well.left, y, volume_icon(s), Some(DockCommand::Mute), a);
        self.slider(g, tk, y, well.left + 40.0, w - 124.0, s.volume, s.muted, Slider::Volume, a);
        self.spot(g, tk, well.right - 34.0, y, if s.mic_muted { "mic_off" } else { "mic" }, Some(DockCommand::Mic), a);
        if s.mic_muted {
            let spot = rect(well.right - 34.0, y, 32.0, 32.0);
            if let Some(plate) = g.polygon(&cut_box(spot)) {
                g.stroke(&plate, tk.signal, a, 1.0);
            }
        }
        y += 36.0;
        g.left("OUTPUT", &g.fonts.tag, rect(well.left + 9.0, y, 100.0, 20.0), tk.soft, a);
        y += 22.0;
        if s.outputs.is_empty() && waiting(s).next().is_none() {
            status_line(g, Line::Empty, "No sound outputs found", rect(well.left + 9.0, y, w - 9.0, LINE), a);
            y += LINE;
        }
        for (id, name, used) in s.outputs.iter().take(4) {
            let r = rect(well.left, y, w, LINE);
            if *used {
                g.fill_round(rect(r.left, r.top + 4.0, 3.0, r.bottom - r.top - 8.0), 0.0, tk.signal, a);
            }
            let ink = if *used { "check" } else { "speaker" };
            // Only true once sound can reach it, and a refused output says how to fix it.
            let line = s.links.iter().find(|l| nightsky_win::bt_audio::is_output(name, &l.name));
            let hit = match line.filter(|l| l.repair) {
                Some(l) => Hit::Do(DockCommand::Repair(l.name.clone())),
                None => Hit::Do(DockCommand::Output(id.clone())),
            };
            let words = match line {
                Some(l) => l.words.as_str(),
                None if *used => "In use",
                None => "",
            };
            self.row(g, tk, r, ink, name, words, hit, a);
            y += LINE;
        }
        // Paired headphones and speakers are outputs too, one click from working.
        for device in waiting(s).cloned().collect::<Vec<_>>() {
            self.paired_row(g, tk, rect(well.left, y, w, LINE), &device, link_of(s, &device.name), a);
            y += LINE;
        }
        if !s.apps.is_empty() {
            y += 4.0;
            g.left("APPS", &g.fonts.tag, rect(well.left + 9.0, y, 100.0, 20.0), tk.soft, a);
            y += 22.0;
        }
        for app in s.apps.iter().take(self.app_room(s)) {
            let next = y + LINE;
            // An app coming or going from the list glides the others along.
            {
                let y = self.row_y(format!("app:{}", app.exe), y);
                let spot = rect(well.left + 6.0, y + 6.0, 20.0, 20.0);
                match art(&app.path).and_then(|p| self.bitmaps.of(g, &p).map(|b| (b, p))) {
                    Some((b, p)) => fitted(g, &b, p.width, p.height, spot, self.bitmaps.fade_of(g, &p) * if app.muted { 0.4 * a } else { a }),
                    None => g.icon("speaker", well.left + 16.0, y + 16.0, 14.0, tk.soft, a),
                }
                self.hits.push((rect(well.left, y, 32.0, LINE), Hit::Do(DockCommand::AppMute(app.exe.clone()))));
                g.left(&app.name, &g.fonts.tiny, rect(well.left + 36.0, y, 94.0, LINE), if app.muted { tk.dim } else { tk.ink }, a);
                self.slider(g, tk, y, well.left + 134.0, w - 180.0, app.level, app.muted, Slider::App(app.exe.clone()), a);
            }
            y = next;
        }
    }

    /// Quick Settings: a tile for each switch (Wi-Fi and Bluetooth with
    /// their lists on the right), the accessibility shortcuts when opened,
    /// volume and brightness, then the battery and the output, each a
    /// click from its own panel.
    fn quick(&mut self, g: &Gfx, tk: &Theme, s: &DockStatus, well: D2D_RECT_F, a: f32) {
        use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING;
        self.heading(g, tk, well, "QUICK SETTINGS", "設定", a);
        let w = well.right - well.left;
        let mut y = well.top + 28.0;
        // A switch Windows has caught up with shows the truth again.
        self.quick_asked.retain(|(t, want, _)| s.quick.get(*t) != Some(*want));
        for (i, which) in [s.wifi_on, s.bluetooth_on].into_iter().enumerate() {
            if self.asked[i].is_some_and(|(want, _)| Some(want) == which) {
                self.asked[i] = None;
            }
        }
        let asked: Vec<_> = self.quick_asked.iter().map(|(t, on, _)| (*t, *on)).collect();
        let tiles = quick_tiles(s, &asked, self.asked[0].map(|(on, _)| on), self.asked[1].map(|(on, _)| on), self.access_open);
        let cell = (w - TILE_GAP * (TILES_ACROSS as f32 - 1.0)) / TILES_ACROSS as f32;
        let warning = self.warned;
        for (i, tile) in tiles.iter().enumerate() {
            let (col, row) = ((i % TILES_ACROSS) as f32, (i / TILES_ACROSS) as f32);
            let box_ = rect(well.left + col * (cell + TILE_GAP), y + row * (TILE_H + TILE_GAP), cell, TILE_H);
            let fill = match self.tile_fill.iter_mut().find(|(k, _)| *k == tile.key) {
                Some((_, f)) => {
                    if !self.drawn {
                        f.snap(if tile.on { 1.0 } else { 0.0 });
                    }
                    f.to(if tile.on { 1.0 } else { 0.0 });
                    clamp01(f.value)
                }
                None => {
                    self.tile_fill.push((tile.key, Spring::mass(if tile.on { 1.0 } else { 0.0 }, Class::Detent)));
                    if tile.on { 1.0 } else { 0.0 }
                }
            };
            let warned = warning.is_some() && matches!(tile.hit, Hit::Warn(_));
            let lit = self.glow(box_);
            if let Some(plate) = g.polygon(&cut_box(box_)) {
                g.fill(&plate, if warned { tk.hot_shade } else { tk.raise }, a);
                g.fill(&plate, tk.accent, fill * a * if warned { 0.0 } else { 1.0 });
                g.stroke(&plate, if warned { tk.hot_line } else { mix(mix(tk.line_strong, tk.ink, lit), tk.accent, fill) }, a, 1.0);
            }
            let ink = if warned { tk.hot_ink } else { mix(tk.ink, tk.on_accent, fill) };
            let soft = if warned { tk.hot_ink } else { mix(tk.soft, tk.on_accent, fill) };
            let more_w = if tile.more.is_some() { 24.0 } else { 0.0 };
            // As Windows lays its tiles out: the icon on top, the name and
            // the state under it, so the names have the tile's width.
            g.icon(tile.icon, box_.left + 19.0, box_.top + 18.0, 16.0, ink, a);
            let (label, detail) = if warned { ("Click again", "The dial drops") } else { (tile.label, tile.detail.as_str()) };
            g.left(label, &g.fonts.small, rect(box_.left + 10.0, box_.top + 30.0, cell - 14.0 - more_w, 18.0), ink, a);
            g.left(detail, &g.fonts.tiny, rect(box_.left + 10.0, box_.top + 47.0, cell - 14.0 - more_w, 15.0), soft, a);
            match &tile.more {
                Some(list) => {
                    // The tile switches; its right edge opens the list behind it.
                    let more = rect(box_.right - more_w, box_.top, more_w, TILE_H);
                    g.line((more.left, box_.top + 10.0), (more.left, box_.bottom - 10.0), mix(tk.line_strong, tk.on_accent, fill), a, 1.0);
                    g.text("›", &g.fonts.small, rect(more.left, more.top, more_w - 6.0, TILE_H), ink, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
                    self.hits.push((rect(box_.left, box_.top, cell - more_w, TILE_H), tile.hit.clone()));
                    self.hits.push((more, list.clone()));
                }
                None => self.hits.push((box_, tile.hit.clone())),
            }
        }
        y += tiles.len().div_ceil(TILES_ACROSS) as f32 * (TILE_H + TILE_GAP);
        if self.awake_open && s.awake.offered {
            g.left("KEEP AWAKE", &g.fonts.tag, rect(well.left + 9.0, y, 200.0, 20.0), tk.soft, a);
            y += 22.0;
            for (icon, words, on, op) in awake_ways(&s.awake) {
                let r = rect(well.left, y, w, LINE);
                if on {
                    g.fill_round(rect(r.left, r.top + 4.0, 3.0, r.bottom - r.top - 8.0), 0.0, tk.signal, a);
                }
                self.row(g, tk, r, icon, &words, if on { "On" } else { "" }, Hit::Do(DockCommand::Awake(op)), a);
                y += LINE;
            }
            y += 4.0;
        }
        if self.access_open && !s.quick.access.is_empty() {
            g.left("ACCESSIBILITY", &g.fonts.tag, rect(well.left + 9.0, y, 200.0, 20.0), tk.soft, a);
            y += 22.0;
            for (access, truth) in &s.quick.access {
                let toggle = nightsky_win::quick::Toggle::Access(*access);
                let on = self.quick_asked.iter().find(|(t, ..)| *t == toggle).map_or(*truth, |(_, want, _)| *want);
                let r = rect(well.left, y, w, LINE);
                if on {
                    g.fill_round(rect(r.left, r.top + 4.0, 3.0, r.bottom - r.top - 8.0), 0.0, tk.signal, a);
                }
                self.row(g, tk, r, access_icon(*access), access.name(), if on { "On" } else { "Off" }, Hit::Do(DockCommand::Quick(toggle, !on)), a);
                y += LINE;
            }
            y += 4.0;
        }
        self.spot(g, tk, well.left, y, volume_icon(s), Some(DockCommand::Mute), a);
        self.slider(g, tk, y, well.left + 40.0, w - 86.0, s.volume, s.muted, Slider::Volume, a);
        y += 38.0;
        if let Some(level) = s.brightness {
            self.spot(g, tk, well.left, y, "brightness", None, a);
            self.slider(g, tk, y, well.left + 40.0, w - 86.0, level as f32 / 100.0, false, Slider::Brightness, a);
            y += 38.0;
        }
        y += 6.0;
        g.line((well.left, y - 3.0), (well.right, y - 3.0), tk.line_strong, a, 1.0);
        let half = (w - 8.0) / 2.0;
        let battery = match s.battery {
            Some((percent, charging)) => {
                let left = if charging { "Charging".to_string() } else { s.battery_left.map_or("On battery".to_string(), |left| format!("{}h {:02}m", left / 3600, (left / 60) % 60)) };
                (if charging { "charging" } else { "battery" }, format!("{percent}%"), left)
            }
            None => ("power", "Power".to_string(), String::new()),
        };
        self.row(g, tk, rect(well.left, y, half, LINE), battery.0, &battery.1, &battery.2, Hit::OpenPanel(PanelKind::Power), a);
        let output = s.outputs.iter().find(|o| o.2).map_or("Sound", |o| o.1.as_str());
        self.row(g, tk, rect(well.left + half + 8.0, y, half, LINE), "speaker", output, "", Hit::OpenPanel(PanelKind::Sound), a);
    }

    fn power(&mut self, g: &Gfx, tk: &Theme, s: &DockStatus, well: D2D_RECT_F, a: f32) {
        self.heading(g, tk, well, "POWER", "電源", a);
        let w = well.right - well.left;
        let mut y = well.top + 26.0;
        if let Some((percent, charging)) = s.battery {
            let glyph = battery_icon(percent, charging).to_string();
            g.center(&glyph, &g.fonts.icon, rect(well.left, y, 32.0, 32.0), tk.ink, a);
            g.left(&format!("{percent}%"), &g.fonts.clock, rect(well.left + 38.0, y - 8.0, 150.0, 46.0), tk.ink, a);
            let line = if charging {
                "Charging".to_string()
            } else {
                s.battery_left.map_or("On battery".to_string(), |left| format!("{}h {:02}m left", left / 3600, (left / 60) % 60))
            };
            g.text(&line, &g.fonts.small, rect(well.left, y + 6.0, w - 8.0, 22.0), tk.soft, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
            y += 44.0;
            form::meter(g, tk.island_form, well.left + 4.0, y, w - 8.0, 14.0, percent as f32 / 100.0, 0.0, if percent <= 15 && !charging { tk.signal } else { tk.ink }, a);
            y += 34.0;
        }
        if let Some(level) = s.brightness {
            self.spot(g, tk, well.left, y, "brightness", None, a);
            self.slider(g, tk, y, well.left + 40.0, w - 86.0, level as f32 / 100.0, false, Slider::Brightness, a);
            y += 40.0;
        }
        let cell = (w - 8.0) / 2.0;
        for (i, (icon, label)) in [("lock", "Lock"), ("sleep", "Sleep"), ("restart", "Restart"), ("power", "Shut down")].iter().enumerate() {
            let what = i as u8;
            let box_ = rect(well.left + (i % 2) as f32 * (cell + 8.0), y + (i / 2) as f32 * 44.0, cell, 38.0);
            let armed = self.armed.filter(|(armed, _)| *armed == what).map(|(_, wait)| wait);
            let lit = self.glow(box_);
            if let Some(plate) = g.polygon(&cut_box(box_)) {
                g.fill(&plate, if armed.is_some() { tk.hot_shade } else { tk.raise }, a);
                g.stroke(&plate, if armed.is_some() { tk.hot_line } else { mix(tk.line_strong, tk.ink, lit) }, a, 1.0);
            }
            let ink = if armed.is_some() { tk.hot_ink } else { tk.ink };
            g.icon(icon, box_.left + 20.0, (box_.top + box_.bottom) / 2.0, 15.0, ink, a);
            match armed {
                Some(wait) => {
                    g.left("Click to confirm", &g.fonts.small, rect(box_.left + 38.0, box_.top + 2.0, cell - 42.0, 19.0), ink, a);
                    g.left("Turn to cancel", &g.fonts.tiny, rect(box_.left + 38.0, box_.top + 18.0, cell - 42.0, 15.0), ink, a);
                    wait.bar(g, box_.left + 8.0, box_.bottom - 4.0, cell - 16.0, 2.0, std::time::Instant::now(), a);
                }
                None => g.left(label, &g.fonts.small, rect(box_.left + 38.0, box_.top, cell - 42.0, 38.0), ink, a),
            }
            // Lock and Sleep are safe at once; the others ask twice.
            let hit = if what < 2 { Hit::Do(DockCommand::Power(what)) } else { Hit::Arm(what) };
            self.hits.push((box_, hit));
        }
    }

    fn calendar(&mut self, g: &Gfx, tk: &Theme, s: &DockStatus, well: D2D_RECT_F, a: f32) {
        use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER;
        let now = today();
        self.calendar.drawn = now;
        self.heading(g, tk, well, &long_date().to_uppercase(), "暦", a);
        let w = well.right - well.left;
        // The month (or year, or ten years) on show: a click goes out to the
        // months, then the years; arrows go back and on; Today comes home.
        let head = well.top + 22.0;
        let (vy, vm) = self.calendar.view;
        let title = match self.calendar.zoom {
            Zoom::Days => format!("{} {vy}", month_name(vm as u16)),
            Zoom::Months => vy.to_string(),
            Zoom::Years => {
                let from = vy - vy.rem_euclid(10);
                format!("{from} – {}", from + 9)
            }
        };
        let title_r = rect(well.left, head, w - 120.0, 24.0);
        let lit = if self.calendar.zoom == Zoom::Years { 0.0 } else { self.glow(title_r) };
        Self::shade(g, tk, title_r, lit, 0.08, a);
        g.left(&title, &g.fonts.small, rect(title_r.left + 8.0, head, title_r.right - title_r.left - 8.0, 24.0), tk.ink, a);
        if self.calendar.zoom != Zoom::Years {
            self.hits.push((title_r, Hit::CalZoom));
        }
        if self.calendar.zoom != Zoom::Days || (vy, vm) != (now.0, now.1) {
            let home = rect(well.right - 116.0, head, 56.0, 24.0);
            let lit = self.glow(home);
            Self::shade(g, tk, home, lit, 0.08, a);
            g.text("Today", &g.fonts.tiny, home, mix(tk.soft, tk.ink, lit), a, DWRITE_TEXT_ALIGNMENT_CENTER);
            self.hits.push((home, Hit::CalToday));
        }
        for (i, (icon, by)) in [("chevron_up", -1), ("chevron_down", 1)].into_iter().enumerate() {
            let arrow = rect(well.right - 56.0 + i as f32 * 28.0, head, 28.0, 24.0);
            let lit = self.glow(arrow);
            Self::shade(g, tk, arrow, lit, 0.08, a);
            g.icon(icon, (arrow.left + arrow.right) / 2.0, head + 12.0, 12.0, mix(tk.soft, tk.ink, lit), a);
            self.hits.push((arrow, Hit::CalStep(by)));
        }
        // The grid slides on from the way it went, and grows in after a zoom.
        let grid = rect(well.left, well.top + 50.0, w, GRID);
        self.cal_area = Some(grid);
        let slide = self.calendar.slide.value;
        let grown = clamp01(self.calendar.zoom_in.value);
        let ga = a * clamp01(1.0 - slide.abs()) * grown;
        let scale = 0.94 + 0.06 * grown;
        let (cx, cy) = ((grid.left + grid.right) / 2.0, (grid.top + grid.bottom) / 2.0);
        g.push_clip(grid);
        g.transform(Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: cx * (1.0 - scale), M32: cy * (1.0 - scale) + on_pixels(slide * 36.0, g.scale) });
        match self.calendar.zoom {
            Zoom::Days => {
                let cell = w / 7.0;
                for (i, letter) in day_letters(self.calendar.start).iter().enumerate() {
                    g.text(letter, &g.fonts.tag, rect(grid.left + i as f32 * cell, grid.top, cell, 18.0), tk.dim, ga, DWRITE_TEXT_ALIGNMENT_CENTER);
                }
                for (i, (y, m, d, here)) in weeks(vy, vm, self.calendar.start).into_iter().enumerate() {
                    let box_ = rect(grid.left + (i % 7) as f32 * cell, grid.top + 20.0 + (i / 7) as f32 * 30.0, cell, 28.0);
                    let is_today = (y, m, d) == now;
                    let lit = self.glow(box_);
                    if let Some(plate) = g.polygon(&cut_box(rect(box_.left + 3.0, box_.top + 1.0, cell - 6.0, 26.0))) {
                        if is_today {
                            g.fill(&plate, tk.accent, ga);
                        } else if lit > 0.01 {
                            g.fill(&plate, tk.ink, 0.1 * lit * ga);
                        }
                    }
                    let ink = if is_today { tk.on_accent } else if here { tk.ink } else { tk.dim };
                    g.text(&d.to_string(), &g.fonts.small, box_, ink, ga, DWRITE_TEXT_ALIGNMENT_CENTER);
                    // A day of the month either side takes you there.
                    if !here {
                        self.hits.push((box_, Hit::CalPick(y, m)));
                    }
                }
            }
            Zoom::Months => {
                let (cw, ch) = (w / 4.0, GRID / 3.0);
                for m in 1..=12u32 {
                    let i = (m - 1) as f32;
                    let box_ = rect(grid.left + (i % 4.0) * cw, grid.top + (i / 4.0).floor() * ch, cw, ch);
                    self.choice(g, tk, box_, &month_name(m as u16)[..3], (vy, m) == (now.0, now.1), true, Hit::CalPick(vy, m), ga);
                }
            }
            Zoom::Years => {
                let from = vy - vy.rem_euclid(10) - 1;
                let (cw, ch) = (w / 4.0, GRID / 3.0);
                for k in 0..12 {
                    let year = from + k;
                    let box_ = rect(grid.left + (k % 4) as f32 * cw, grid.top + (k / 4) as f32 * ch, cw, ch);
                    let here = (1..=10).contains(&k);
                    self.choice(g, tk, box_, &year.to_string(), year == now.0, here, Hit::CalPick(year, 0), ga);
                }
            }
        }
        g.transform(Matrix3x2::identity());
        g.pop_clip();
        let mut y = well.top + 50.0 + GRID + 4.0;
        g.line((well.left, y), (well.right, y), tk.line_strong, a, 1.0);
        y += 4.0;
        let w = well.right - well.left;
        match &s.notes {
            Some(notes) => {
                g.left("NOTIFICATIONS", &g.fonts.tag, rect(well.left + 9.0, y, 160.0, 22.0), tk.soft, a);
                if let Some(note) = self.reading.and_then(|id| notes.iter().find(|n| n.id == id)) {
                    y += 24.0;
                    g.left(&format!("{} · {}", note.app, note.title), &g.fonts.small, rect(well.left + 8.0, y, w - 16.0, 20.0), tk.ink, a);
                    let bottom = y + self.note_room() as f32 * 46.0 - ROW;
                    g.wrapped(&note.text, &g.fonts.tiny, rect(well.left + 8.0, y + 22.0, w - 16.0, bottom - y - 26.0), tk.soft, a);
                    self.row(g, tk, rect(well.left, bottom, w, ROW - 4.0), "close", "Clear it", "", Hit::Do(DockCommand::Dismiss(Some(note.id))), a);
                    return;
                }
                if notes.is_empty() {
                    self.clear_all = None;
                }
                self.clearing.retain(|(id, _)| notes.iter().any(|n| n.id == *id));
                if !notes.is_empty() {
                    let clear = rect(well.right - 70.0, y, 70.0, 22.0);
                    let lit = self.glow(clear);
                    g.text("Clear all", &g.fonts.tiny, clear, mix(tk.soft, tk.ink, lit), a, DWRITE_TEXT_ALIGNMENT_TRAILING);
                    self.hits.push((clear, Hit::Do(DockCommand::Dismiss(None))));
                }
                // More than there's room for: older ones a page at a time, by
                // a click here or the wheel over them.
                let room = self.note_room();
                let pages = notes.len().div_ceil(room).max(1);
                self.note_pages = pages;
                self.notes_page %= pages;
                if pages > 1 {
                    let more = rect(well.right - 150.0, y, 70.0, 22.0);
                    let label = format!("{} of {}", self.notes_page + 1, pages);
                    let lit = self.glow(more);
                    g.text(&label, &g.fonts.tiny, more, mix(tk.soft, tk.ink, lit), a, DWRITE_TEXT_ALIGNMENT_TRAILING);
                    self.hits.push((more, Hit::NotesPage));
                }
                y += 24.0;
                self.notes_area = Some(rect(well.left, y, w, room as f32 * 46.0));
                if notes.is_empty() {
                    status_line(g, Line::Empty, "Nothing new", rect(well.left + 9.0, y, w - 9.0, 24.0), a);
                }
                for (place, note) in notes.iter().skip(self.notes_page * room).take(room).enumerate() {
                    // Cleared, it slides out to the right; the ones under it
                    // glide up once it's gone.
                    let gone = self.going(note.id, place);
                    let ny = self.row_y(format!("note:{}", note.id), y);
                    let (dx, na) = (on_pixels(gone * 48.0, g.scale), a * (1.0 - gone));
                    let r = rect(well.left + dx, ny, w, 44.0);
                    let lit = self.glow(rect(well.left, ny, w, 44.0));
                    Self::shade(g, tk, r, lit, 0.08, na);
                    g.left(&format!("{} · {}", note.app, note.title), &g.fonts.small, rect(r.left + 8.0, ny + 3.0, w - 30.0, 20.0), tk.ink, na);
                    g.left(&note.text, &g.fonts.tiny, rect(r.left + 8.0, ny + 22.0, w - 30.0, 18.0), tk.soft, na);
                    let clear = rect(r.right - 26.0, r.top + 4.0, 22.0, 22.0);
                    g.icon("x", (clear.left + clear.right) / 2.0, (clear.top + clear.bottom) / 2.0, 11.0, tk.ink, na * lit);
                    if gone == 0.0 {
                        // A click opens the app, as in Windows; the cross clears it.
                        self.hits.push((r, Hit::Do(DockCommand::OpenNote(note.id))));
                        self.hits.push((clear, Hit::Do(DockCommand::Dismiss(Some(note.id)))));
                    }
                    y += 46.0;
                }
            }
            None => {
                // Everything is here or nowhere: this panel doesn't send you to Windows.
                let r = rect(well.left, y, w, 38.0);
                if s.notes_on {
                    status_line(g, Line::Failed, "Windows hasn't let Project Night Sky read them", rect(r.left + 8.0, r.top, w - 8.0, 38.0), a);
                } else {
                    self.row(g, tk, r, "notification", "Notifications are off", "Settings", Hit::Do(DockCommand::Settings), a);
                }
            }
        }
    }

    /// One of the calendar's months or years: today's is filled, those outside
    /// the ten years on show are dimmed.
    #[allow(clippy::too_many_arguments)]
    fn choice(&mut self, g: &Gfx, tk: &Theme, box_: D2D_RECT_F, label: &str, now: bool, here: bool, hit: Hit, a: f32) {
        use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER;
        let lit = self.glow(box_);
        if let Some(plate) = g.polygon(&cut_box(rect(box_.left + 4.0, box_.top + 8.0, box_.right - box_.left - 8.0, box_.bottom - box_.top - 16.0))) {
            if now {
                g.fill(&plate, tk.accent, a);
            } else if lit > 0.01 {
                g.fill(&plate, tk.ink, 0.1 * lit * a);
            }
        }
        let ink = if now { tk.on_accent } else if here { tk.ink } else { tk.dim };
        g.text(label, &g.fonts.small, box_, ink, a, DWRITE_TEXT_ALIGNMENT_CENTER);
        self.hits.push((box_, hit));
    }

    fn preview(&mut self, g: &Gfx, tk: &Theme, item: Option<&DockItem>, well: D2D_RECT_F, a: f32) {
        let Some(item) = item else { return };
        if item.windows.len() > THUMBS {
            let w = well.right - well.left - if self.cursor.at().is_some() { MORE } else { 0.0 };
            for (i, (hwnd, title)) in item.windows.iter().take(LISTED).enumerate() {
                let cell = rect(well.left, well.top + i as f32 * ROW, w, ROW - 4.0);
                let lit = self.glow(cell);
                Self::shade(g, tk, cell, lit, 0.1, a);
                g.left(title, &g.fonts.small, rect(cell.left + 8.0, cell.top + 8.0, w - 44.0, 20.0), tk.ink, a);
                let close = rect(cell.right - 30.0, cell.top + 4.0, 26.0, ROW - 12.0);
                g.icon("x", (close.left + close.right) / 2.0, (close.top + close.bottom) / 2.0, 11.0, tk.ink, a * lit);
                self.hits.push((cell, Hit::Do(DockCommand::Focus(*hwnd))));
                self.hits.push((close, Hit::Do(DockCommand::CloseWindow(*hwnd))));
            }
        } else {
            self.thumb_cells(g, tk, item, well, a);
        }
        // The dial has no right click, so the app's menu is here for it.
        if self.cursor.at().is_some() {
            let more = rect(well.right - 26.0, well.top + 2.0, 24.0, 24.0);
            let lit = self.glow(more);
            g.icon("more", (more.left + more.right) / 2.0, (more.top + more.bottom) / 2.0, 14.0, mix(tk.soft, tk.ink, lit), a);
            self.hits.push((more, Hit::Menu(item.key.clone())));
        }
    }

    /// Up to three windows, each with its live picture over it.
    fn thumb_cells(&mut self, g: &Gfx, tk: &Theme, item: &DockItem, well: D2D_RECT_F, a: f32) {
        for (i, (hwnd, title)) in item.windows.iter().take(THUMBS).enumerate() {
            let cell = rect(well.left + i as f32 * 196.0, well.top, 188.0, well.bottom - well.top);
            let lit = self.glow(cell);
            Self::shade(g, tk, cell, lit, 0.1, a);
            g.left(title, &g.fonts.tiny, rect(cell.left + 6.0, cell.top + 2.0, 158.0, 18.0), mix(tk.soft, tk.ink, lit), a);
            let close = rect(cell.right - 22.0, cell.top + 2.0, 20.0, 18.0);
            g.icon("x", (close.left + close.right) / 2.0, (close.top + close.bottom) / 2.0, 11.0, tk.ink, a * lit);
            self.hits.push((cell, Hit::Do(DockCommand::Focus(*hwnd))));
            self.hits.push((close, Hit::Do(DockCommand::CloseWindow(*hwnd))));
        }
    }

    fn app_menu(&mut self, g: &Gfx, tk: &Theme, item: Option<&DockItem>, desks: &Desks, well: D2D_RECT_F, a: f32) {
        let Some(item) = item else { return };
        let key = item.key.clone();
        self.heading(g, tk, well, &item.name.to_uppercase(), "", a);
        let w = well.right - well.left;
        let mut y = well.top + 24.0;
        self.row(g, tk, rect(well.left, y, w, ROW), "add", "New window", "", Hit::Do(DockCommand::NewWindow(key.clone())), a);
        y += ROW;
        let pin = if item.pinned { DockCommand::Unpin(key.clone()) } else { DockCommand::Pin(key.clone()) };
        self.row(g, tk, rect(well.left, y, w, ROW), "star", if item.pinned { "Unpin" } else { "Pin" }, "", Hit::Do(pin), a);
        y += ROW;
        if !item.windows.is_empty() {
            self.row(g, tk, rect(well.left, y, w, ROW), "close", if item.windows.len() > 1 { "Close all windows" } else { "Close window" }, "", Hit::Do(DockCommand::Close(key.clone())), a);
            y += ROW;
        }
        // Its windows here to another desktop, as Task View's Move to does:
        // the dock gives desktops no room of its own.
        let moves = move_targets(item, desks);
        if !moves.is_empty() {
            g.left("MOVE TO", &g.fonts.tag, rect(well.left + 9.0, y, w - 9.0, 22.0), tk.soft, a);
            y += 22.0;
            for (name, to) in moves {
                let icon = if to.is_some() { "desktops" } else { "add" };
                self.row(g, tk, rect(well.left, y, w, ROW), icon, &name, "", Hit::Do(DockCommand::Desk(DeskAsk::MoveApp(key.clone(), to))), a);
                y += ROW;
            }
        }
        // What it opened lately, as its jump list has it, fading in as it comes.
        let a = a * clamp01(self.recent_in.value);
        if let Some(files) = self.recent_of(&key).map(<[_]>::to_vec) {
            g.left("RECENT", &g.fonts.tag, rect(well.left + 9.0, y, w - 9.0, 22.0), tk.soft, a);
            y += 22.0;
            for (name, path) in files {
                self.row(g, tk, rect(well.left, y, w, ROW), "open_file", &name, "", Hit::Do(DockCommand::OpenFiles(key.clone(), vec![path])), a);
                y += ROW;
            }
        }
    }

    /// An app's recent files, once its menu has them.
    pub fn set_recent(&mut self, key: String, files: Vec<(String, String)>) {
        if self.recent.as_ref().is_none_or(|(k, f)| *k != key || *f != files) {
            self.recent_in.snap(0.0);
            self.recent_in.to(1.0);
        }
        self.recent = (!files.is_empty()).then_some((key, files));
        self.dirty = true;
    }

    fn recent_of(&self, key: &str) -> Option<&[(String, String)]> {
        self.recent.as_ref().filter(|(k, _)| k == key).map(|(_, files)| files.as_slice())
    }

    fn bar_menu(&mut self, g: &Gfx, tk: &Theme, well: D2D_RECT_F, a: f32) {
        self.heading(g, tk, well, "TASKBAR", "機能", a);
        let w = well.right - well.left;
        let y = well.top + 24.0;
        self.row(g, tk, rect(well.left, y, w, ROW), "desktops", "Desktops", "", Hit::Desktops, a);
        self.row(g, tk, rect(well.left, y + ROW, w, ROW), "chart", "Task Manager", "", Hit::Do(DockCommand::TaskManager), a);
        self.row(g, tk, rect(well.left, y + 2.0 * ROW, w, ROW), "dial", "Project Night Sky settings", "", Hit::Do(DockCommand::Settings), a);
    }

    /// The wallpaper's menu: choose, next and the one before, shuffle, hold
    /// rotation, never again, where it's from, and your sets.
    fn wall_menu(&mut self, g: &Gfx, tk: &Theme, wall: &WallMenu, well: D2D_RECT_F, a: f32) {
        self.heading(g, tk, well, "WALLPAPER", "壁紙", a);
        let w = well.right - well.left;
        let mut y = well.top + 24.0;
        for (icon, label, value, hit) in wall_rows(wall) {
            self.row(g, tk, rect(well.left, y, w, ROW), icon, label, value, hit, a);
            y += ROW;
        }
        let sets = wall_sets(wall);
        if !sets.is_empty() {
            g.left("SETS", &g.fonts.tag, rect(well.left + 9.0, y, w - 9.0, 22.0), tk.soft, a);
            y += 22.0;
            for (name, on) in sets {
                let hit = Hit::Do(DockCommand::Wallpaper(format!("wallpaper:set:{name}"), 0.5));
                self.row(g, tk, rect(well.left, y, w, ROW), "wallpaper", name, if on { "IN USE" } else { "" }, hit, a);
                y += ROW;
            }
        }
    }

    fn nightsky_menu(&mut self, g: &Gfx, tk: &Theme, menu: &NightSkyMenu, well: D2D_RECT_F, a: f32) {
        self.heading(g, tk, well, "Project Night Sky", "本体", a);
        let w = well.right - well.left;
        g.left(&menu.status, &g.fonts.tiny, rect(well.left + 9.0, well.top + 20.0, w - 9.0, 18.0), tk.soft, a);
        let y = well.top + 44.0;
        let warned = self.warned;
        let (pause_icon, pause) = if menu.paused { ("play", "Resume Project Night Sky") } else { ("pause", "Pause Project Night Sky") };
        let quit = if warned.is_some() { "Dial will drop. Click again." } else { "Close Project Night Sky" };
        let lines = [
            ("dial", "Project Night Sky settings", "", Hit::Do(DockCommand::NightSky("settings"))),
            (pause_icon, pause, "", Hit::Do(DockCommand::NightSky("pause"))),
            ("edit", "Edit settings file", "", Hit::Do(DockCommand::NightSky("edit"))),
            ("folder", "Open settings folder", "", Hit::Do(DockCommand::NightSky("folder"))),
            ("refresh", "Reload settings", "", Hit::Do(DockCommand::NightSky("reload"))),
            ("power", "Start with Windows", if menu.autostart { "ON" } else { "OFF" }, Hit::Do(DockCommand::NightSky("autostart"))),
            ("close", quit, "", if menu.dial { Hit::Warn(DockCommand::NightSky("quit")) } else { Hit::Do(DockCommand::NightSky("quit")) }),
        ];
        for (i, (icon, label, value, hit)) in lines.into_iter().enumerate() {
            self.row(g, tk, rect(well.left, y + i as f32 * ROW, w, ROW), icon, label, value, hit, a);
        }
        if let Some(wait) = warned {
            wait.bar(g, well.left + 38.0, y + 7.0 * ROW - 5.0, w - 46.0, 2.0, std::time::Instant::now(), a);
        }
    }

    /// The window's bounds in physical pixels, for its size.
    pub fn canvas(scale: f32) -> (u32, u32) {
        ((CANVAS.0 * scale) as u32, (CANVAS.1 * scale) as u32)
    }

    /// The panel's own area in the window, for taking the pointer: where it
    /// ends up, with room for its shadow, so it doesn't change as it rises.
    pub fn area(&self, seen: &Seen, screen_w: f32) -> D2D_RECT_F {
        let (w, h) = self.size(seen);
        let r = self.place(seen, screen_w).1;
        let (w, h) = (w.max(r.right - r.left), h.max(r.bottom - r.top));
        rect(r.left - 6.0, CANVAS.1 - h - 12.0, w + 12.0, h + 12.0)
    }
}

/// How many rows the wallpaper's menu has above its sets.
const WALL_ROWS: usize = 8;
/// How many sets it lists at most.
const WALL_SETS: usize = 6;

/// The wallpaper menu's rows: icon, words, the value on the right, and what it does.
fn wall_rows(wall: &WallMenu) -> [(&'static str, &'static str, &'static str, Hit); WALL_ROWS] {
    let act = |s: &str| Hit::Do(DockCommand::Wallpaper(s.to_string(), 0.5));
    let (hold_icon, hold) = if wall.kept { ("play", "Resume rotation") } else { ("pause", "Pause rotation") };
    let show = if wall.key.starts_with("we:") { "Show in Workshop" } else { "Show in folder" };
    [
        ("wallpaper", "Choose wallpaper…", "", act("wallpaper:pick")),
        ("next", "Next", "", act("wallpaper:next")),
        ("previous", "Previous", "", act("wallpaper:previous")),
        ("folder", "Choose a folder…", "", act("wallpaper:folder")),
        ("shuffle", "Shuffle", "", act("wallpaper:shuffle")),
        (hold_icon, hold, if wall.kept { "KEPT" } else { "" }, act("wallpaper:keep")),
        ("unavailable", "Never show again", "", act("wallpaper:never")),
        (if wall.key.starts_with("we:") { "steam" } else { "folder" }, show, "", Hit::Do(DockCommand::WallpaperShow)),
    ]
}

/// Your sets for the menu, at most a few, and which is in use.
fn wall_sets(wall: &WallMenu) -> Vec<(&str, bool)> {
    wall.sets.iter().take(WALL_SETS).map(|s| (s.as_str(), s.eq_ignore_ascii_case(&wall.set))).collect()
}

fn inside(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Two lists sharing `spare` lines: whichever is longer gives way.
fn share(mut one: usize, mut other: usize, spare: usize) -> (usize, usize) {
    while one + other > spare && one + other > 2 {
        if one >= other {
            one -= 1;
        } else {
            other -= 1;
        }
    }
    (one, other)
}

/// What a slider at `level` asks of the app.
fn asks(slider: &Slider, level: f32) -> DockCommand {
    match slider {
        Slider::Volume => DockCommand::Volume(level),
        Slider::Brightness => DockCommand::Brightness((level * 100.0).round() as u32),
        Slider::App(exe) => DockCommand::AppVolume(exe.clone(), level),
    }
}

/// A turning arrow, while something's being looked for.
fn spinner(g: &Gfx, tk: &Theme, x: f32, y: f32, since: std::time::Instant, a: f32) {
    let turn = if motion::calm() { 0.0 } else { motion::feel().ms(since.elapsed().as_secs_f32() * 1000.0) / 1000.0 * std::f32::consts::TAU };
    let (s, c) = turn.sin_cos();
    g.transform(Matrix3x2 { M11: c, M12: s, M21: -s, M22: c, M31: x - c * x + s * y, M32: y - s * x - c * y });
    g.icon("refresh", x, y, 13.0, tk.soft, a);
    g.transform(Matrix3x2::identity());
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "panel_pictures.rs"]
mod pictures;
