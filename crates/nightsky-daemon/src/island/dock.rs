//! The taskbar, in the same armour as the island: Start, your apps, then the
//! system: an arrow to the tray, Wi-Fi, sound and battery each with a panel of
//! its own, the clock, and a sliver for the desktop. Nothing sends you out to
//! Windows. Under the pointer an icon rides up on a piston with its own plate,
//! brackets snap round it and a scan sweeps it, pushing its neighbours aside. A
//! press slams it down. It draws nothing at rest except when the clock changes.

use std::sync::Arc;
use std::time::Instant;

use nightsky_theme::Form;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows_numerics::Matrix3x2;

use super::Art;
use super::form;
use super::gfx::{Gfx, rect};
use super::kit::{BLACK, brackets, clamp01, cut_corners, dial_mark, filled, fitted_small, size, within};
use super::mass::{self, Class, Move, on_pixels};
use super::motion::{self, FLASH_MS, FLASH_PULSES, HOP_KEEP, HOP_UP_MS, SETTLE_MS};
use nightsky_theme::mix;
use super::nav::{Cursor, Turned};
use super::spring::Spring;
use super::time::{minute_now, until_next_minute};
use super::unit::Pictures;

/// An app on the taskbar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DockItem {
    pub key: String,
    pub name: String,
    pub icon: String,
    /// Its windows, the last used first: (window, title).
    pub windows: Vec<(isize, String)>,
    pub active: bool,
    pub pinned: bool,
    /// One of its windows is asking for attention.
    pub flashing: bool,
    /// How far something of its own has got (a download, a copy), 0 to 1.
    pub progress: Option<f32>,
    /// Its windows are all on other virtual desktops: a mark in its corner.
    pub elsewhere: bool,
}

/// An icon from the tray.
#[derive(Clone, Debug, PartialEq)]
pub struct TrayItem {
    pub owner: isize,
    pub id: u32,
    pub tip: String,
    /// The tip is for the tray to show: an app on the newest interface may
    /// draw its own popup instead.
    pub shows_tip: bool,
    pub art: Arc<Art>,
}

/// An app making sound.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundApp {
    pub exe: String,
    pub path: String,
    pub name: String,
    pub level: f32,
    pub muted: bool,
}

/// What the system icons and their panels show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DockStatus {
    pub wifi_on: Option<bool>,
    pub network: Option<(String, u32)>,
    pub networks: Vec<nightsky_win::system::Network>,
    /// Windows won't list them: its Location is off.
    pub location_off: bool,
    pub bluetooth_on: Option<bool>,
    pub paired: Vec<nightsky_win::system::Paired>,
    pub volume: f32,
    pub muted: bool,
    pub mic_muted: bool,
    /// The dial is connected, and it lives on Bluetooth.
    pub dial: bool,
    /// You use a dial, connected right now or not.
    pub uses_dial: bool,
    /// Where each audio device being followed has got to.
    pub links: Vec<LinkLine>,
    /// The System wheel has Type on it, which fills a panel's text box.
    pub type_wheel: bool,
    pub brightness: Option<u32>,
    pub battery: Option<(u8, bool)>,
    /// A cable connection is up.
    pub wired: bool,
    pub battery_left: Option<u32>,
    /// Sound outputs: (id, name, in use).
    pub outputs: Vec<(String, String, bool)>,
    pub apps: Vec<SoundApp>,
    pub notes: Option<Vec<nightsky_win::system::Note>>,
    /// You asked for them: if there are none to show, Windows didn't allow it.
    pub notes_on: bool,
    pub nightsky: NightSkyMenu,
    /// The virtual desktops, for the Desktops panel and an app's menu.
    pub desks: Desks,
    /// Quick Settings' other switches, as Windows has them.
    pub quick: nightsky_win::quick::State,
    /// The wallpaper, for its part on the bar and its menu.
    pub wall: WallMenu,
    /// Keep awake, for its tile.
    pub awake: AwakeState,
}

/// Keep awake as Quick Settings shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AwakeState {
    /// Project Night Sky can do it here (false only before it has said so).
    pub offered: bool,
    /// Until when, while it's on.
    pub until: Option<String>,
    /// On until you turn it off.
    pub by_hand: bool,
    /// On while this program runs, by its file name.
    pub with: Option<String>,
    /// Programs open now to keep it on for: (file name, name).
    pub apps: Vec<(String, String)>,
}

/// The wallpaper as the dock shows it: a small picture, and what its menu offers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WallMenu {
    /// The small picture's file (the wallpaper, or a Wallpaper Engine item's preview).
    pub thumb: String,
    pub name: String,
    /// What it is: a picture's path, or `we:<id>`.
    pub key: String,
    /// Your sets, and the one in use.
    pub sets: Vec<String>,
    pub set: String,
    /// Rotation is held on this one (Keep).
    pub kept: bool,
}

/// The virtual desktops, as the Desktops panel and an app's menu show them.
/// The bar itself gives them no room: the island names the one you go to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Desks {
    /// Each desktop's id (to follow it as it moves), its name, the icons of
    /// the apps open on it, and how many windows.
    pub ids: Vec<u128>,
    pub names: Vec<String>,
    /// Each has a name of its own (else it's Windows' "Desktop N").
    pub named: Vec<bool>,
    pub apps: Vec<Vec<String>>,
    pub windows: Vec<usize>,
    pub current: usize,
    /// Everything can be done to them; without, renaming and reordering are off.
    pub full: bool,
}

/// What the dock and its Desktops panel ask of the desktops: each desktop by
/// its id, so one added or closed meanwhile can't turn it into another.
#[derive(Clone, Debug, PartialEq)]
pub enum DeskAsk {
    Go(u128),
    New,
    Close(u128),
    Rename(u128, String),
    /// A desktop to another place (from 0).
    Reorder(u128, usize),
    /// An app's windows on this desktop to another (None: a new one).
    MoveApp(String, Option<u128>),
}

/// Where an audio device has got to, in the panel's words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkLine {
    pub name: String,
    pub words: String,
    /// Still working on it.
    pub busy: bool,
    /// It's refusing sound in a way that Repair fixes.
    pub repair: bool,
}

/// What Project Night Sky's own menu shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NightSkyMenu {
    /// The window behind Project Night Sky's icon in the tray.
    pub icon: isize,
    pub status: String,
    pub paused: bool,
    pub autostart: bool,
    /// Quitting drops a dial, so it asks twice.
    pub dial: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// Keys held with a click on the bar, which change what it does as on the taskbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
}

/// What the window on top has done to a dock's screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cover {
    /// Nothing: the dock is up.
    #[default]
    Open,
    /// A maximized window: the dock slides away, and the pointer at the bottom
    /// edge or an app asking for you brings it back, as an auto-hiding taskbar.
    Maximized,
    /// A window with the screen to itself: a video, a browser's F11, a game in a
    /// window. The dock slides away and its window comes down, so nothing at the
    /// bottom edge (a player's own controls, a wheel aimed downwards) brings it
    /// over what you watch. The dial can, and it goes again after.
    FullScreen,
}

/// An app's key, its level and whether it's muted (none: it plays nothing), and when it was turned.
type Heard = (String, Option<(f32, bool)>, Instant);

/// Another screen's dock: the apps with windows open on it, and what the window
/// on top there does to it.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenDock {
    pub screen: isize,
    pub items: Vec<DockItem>,
    pub cover: Cover,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DockShow {
    Items(Vec<DockItem>),
    Tray(Vec<TrayItem>),
    Status(Box<DockStatus>),
    /// The master volume moved, from anywhere.
    Volume(f32, bool),
    /// An app's own volume, just turned: its level and whether it's muted,
    /// or none when it has no sound.
    AppLevel(String, Option<(f32, bool)>),
    /// A maximised or full-screen window has the screen: it slides away.
    Hidden(Cover),
    /// A game has the screen: once away, not a pixel of it is left over the game.
    Game(bool),
    /// Opens Project Night Sky's menu, or closes any panel, without the pointer (for checks).
    Check(bool),
    /// An app's recent files, for its menu: (key, [(name, path)]).
    Recent(String, Vec<(String, String)>),
    /// The docks on the other screens; none when they keep Windows' taskbar.
    Screens(Vec<ScreenDock>),
    /// The virtual desktops changed.
    Desktops(Desks),
    /// Opens a panel over the bar, without the pointer (the dial, a command).
    Open(super::panel::PanelKind),
    /// A key's press on the part whose panel this is (Win+N, the clock's):
    /// it opens over that part, or closes, as a click there does.
    Toggle(super::panel::PanelKind),
    /// A window flew into this app's icon on the dock of that screen: the
    /// icon takes it as a press.
    Hit(String, isize),
    /// A window is flying into one of this screen's icons or out of it
    /// for so long: the bar comes up for it if it was away, and stays up
    /// until it's done and a moment after.
    Lift(isize, std::time::Duration),
    Off,
}

/// How long an app's volume shows on it after the last turn.
const HEARD: std::time::Duration = std::time::Duration::from_millis(1200);

/// How long the bar stays up after a window lands in it, or comes out of
/// it, if it was away.
const LINGER: std::time::Duration = std::time::Duration::from_millis(600);

/// What a click on the taskbar or one of its panels asks the app to do.
#[derive(Clone, Debug, PartialEq)]
pub enum DockCommand {
    Activate(String),
    /// The same, from another screen's dock: its windows on that screen.
    ActivateOn(String, isize),
    Close(String),
    /// A middle click set to close: one window, or an app's several as
    /// `[dock] group` says.
    MiddleClose(String),
    /// Ctrl and a middle click, when that ends a task: asks once first.
    EndTask(String),
    /// Turns this app's own volume by so much (of 1): the wheel over it.
    AppTurn(String, f32),
    /// Mutes this app, or lets it be heard: Shift and a middle click.
    AppHush(String),
    NewWindow(String),
    /// Opens the app as administrator: Ctrl+Shift and a click.
    RunAsAdmin(String),
    /// A pinned app dragged to this place among the pinned apps.
    MovePin(String, usize),
    /// An app's menu opened: its recent files are wanted.
    WantRecent(String),
    /// Opens these files with this app: a recent one, or ones dropped on it.
    OpenFiles(String, Vec<String>),
    /// Brings this app's window up, as a file dragged over it on the taskbar does.
    Raise(String),
    Pin(String),
    Unpin(String),
    Focus(isize),
    /// A window's own menu, at a point on screen (none: where the pointer is).
    WindowMenu(isize, Option<(i32, i32)>),
    CloseWindow(isize),
    Tray { owner: isize, id: u32, click: nightsky_win::tray::Click },
    /// Opens the app a notification is from, as clicking it in Windows does, and clears it.
    OpenNote(u32),
    /// The pointer came onto a tray icon (`on`) or left it.
    TrayHover { owner: isize, id: u32, on: bool },
    /// Keys, like Windows' Start menu or the desktop.
    Keys(&'static [u16]),
    /// The Start button: Project Night Sky's Start, or Windows', as `[start] button` says.
    /// On `screen`, the screen of the dock it was on (none: the main dock's),
    /// and pressed by the dial rather than a click.
    Start { screen: Option<isize>, dial: bool },
    Wifi(bool),
    /// Windows' page where Location is switched on.
    LocationPage,
    Bluetooth(bool),
    /// One of Quick Settings' other switches, on or off.
    Quick(nightsky_win::quick::Toggle, bool),
    /// Keep awake: on, off, for a while or while a program runs.
    Awake(nightsky_engine::AwakeOp),
    /// Asks a Bluetooth audio device to connect, or to let go.
    Pair(String, bool),
    /// Brings an output's sound format back in line. By device name.
    Repair(String),
    /// Joins a network, with its password if it's new.
    Join(String, Option<String>),
    Leave,
    Volume(f32),
    Mute,
    Mic,
    AppVolume(String, f32),
    AppMute(String),
    Brightness(u32),
    /// The power panel is opening: find out how bright the screen is.
    WantBrightness,
    Output(String),
    /// 0 lock, 1 sleep, 2 restart, 3 shut down.
    Power(u8),
    /// Clears a notification, or all of them.
    Dismiss(Option<u32>),
    TaskManager,
    Settings,
    /// A line of Project Night Sky's own menu.
    NightSky(&'static str),
    /// The dial is the engine's again: the overlays let go of it, or a pointer took over.
    NavLeft,
    /// A text box in a panel came up, or went: it wants the keyboard or the Type wheel.
    WantsText(bool),
    /// A panel needs fresh readings; `true` looks for networks too.
    Refresh(bool),
    /// Something for the virtual desktops.
    Desk(DeskAsk),
    /// A live activity's button: (its id, which button).
    Act(String, usize),
    /// A wallpaper action (`wallpaper:next`…), from the dock's part `x` of the
    /// way along the screen: the transition starts there.
    Wallpaper(String, f32),
    /// Shows the wallpaper in its folder, or a Wallpaper Engine item in the Workshop.
    WallpaperShow,
}

pub const WIN: u16 = 0x5B;

/// A part of the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Start,
    App(usize),
    Arrow,
    Wifi,
    Sound,
    Power,
    /// The wallpaper: a small picture of it.
    Wallpaper,
    Clock,
    Desktop,
}

/// What a click on the bar does: tells the app, or opens a panel at `x`.
#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    Command(DockCommand),
    Panel(super::panel::PanelKind, f32),
}

#[cfg(test)]
const CELL: f32 = 46.0;
const ICON: f32 = 28.0;
pub const BAR: f32 = 50.0;
/// Room above the bar for swollen icons and their labels.
pub const HEAD: f32 = 58.0;
const ARROW: f32 = 28.0;
/// Each of Wi-Fi, sound and battery.
const SYSTEM: f32 = 36.0;
const CLOCK: f32 = 60.0;
/// The wallpaper's part, and its small picture (16:10).
const WALL: f32 = 44.0;
const THUMB: (f32, f32) = (30.0, 19.0);
const SLIVER: f32 = 10.0;
/// How much the icon under the pointer grows, and how far that reaches.
const SWELL: f32 = 0.24;
#[cfg(test)]
const REACH: f32 = 78.0;
/// How far above the bar an icon rises under the pointer, and takes a click.
const RISE: f32 = 18.0;
/// How long the pointer rests on an app before its windows show.
pub const PREVIEW_MS: u128 = 380;

struct Slot {
    item: DockItem,
    presence: Spring,
    leaving: bool,
    /// How much it's showing as the active app.
    lit: Spring,
    /// How far it's drawn from its place: a move along the bar glides.
    shift: Spring,
    /// How much its running mark shows: it has windows.
    running: Spring,
    /// How much it's asking for attention, and since when.
    flash: Spring,
    flash_since: Option<Instant>,
    /// Opening from the dock: since when it hops, a gravity bounce.
    hop: Option<Instant>,
}

impl Slot {
    fn new(item: DockItem) -> Self {
        // Arriving and leaving are Medium; its lights fade as Light.
        let mut presence = Spring::mass(0.0, Class::Medium);
        presence.to(1.0);
        let lit = Spring::mass(if item.active { 1.0 } else { 0.0 }, Class::Light);
        let running = Spring::mass(if item.windows.is_empty() { 0.0 } else { 1.0 }, Class::Light);
        let (flash, flash_since) = if item.flashing { (Spring::mass(1.0, Class::Light), Some(Instant::now())) } else { (Spring::mass(0.0, Class::Light), None) };
        Self { item, presence, leaving: false, lit, shift: Spring::mass(0.0, Class::Medium), running, flash, flash_since, hop: None }
    }

    fn settled(&self) -> bool {
        self.presence.settled() && self.lit.settled() && self.shift.settled() && self.running.settled() && self.flash.settled()
    }

    /// Still pulsing for attention, rather than holding.
    fn pulsing(&self) -> bool {
        self.flash_since.is_some_and(|at| motion::feel().ms(at.elapsed().as_secs_f32() * 1000.0) < FLASH_MS * FLASH_PULSES)
    }

    /// Hopping, as it opens: real ms in, until its bounce is done.
    fn hopping(&self) -> Option<f32> {
        let ms = self.hop?.elapsed().as_secs_f32() * 1000.0; // real time: a mass move, the feel in its time
        (ms < Hop::now().ms() && !motion::calm()).then_some(ms)
    }
}

pub struct Dock {
    slots: Vec<Slot>,
    pub on: bool,
    cover: Cover,
    game: bool,
    reveal: Spring,
    /// The pointer, in window DIPs, and how far the swell has grown.
    pointer: Option<(f32, f32)>,
    x: Spring,
    swell: Spring,
    pressed: Option<(Part, Instant)>,
    /// Up for a window flying in or out until then.
    lifted: Option<Instant>,
    minute: u32,
    dirty: bool,
    /// It jumped away, and the frame that takes it off the screen is still to come.
    clearing: bool,
    /// Nothing but the Start gear moved in the last step: the next frame can
    /// draw its cell alone, everything else standing as last drawn.
    still: bool,
    pub tray: Vec<TrayItem>,
    pub status: DockStatus,
    /// What the pointer has rested on, since when.
    resting: Option<(Part, Instant)>,
    /// What was just clicked: its preview waits until the pointer has left it.
    clicked: Option<Part>,
    /// One of its panels is open.
    panel_open: bool,
    /// Another screen's dock: Start, its apps and the clock, as Windows' extra
    /// taskbars have; the tray and the system live on the main screen's.
    slim: bool,
    /// Plates and lamps on their way up, or on their way back down.
    lights: Vec<(Part, Spring)>,
    /// The name above what's under the pointer: how shown, where, how wide.
    label: Spring,
    label_x: Spring,
    label_w: Spring,
    label_text: String,
    /// The dial's highlight, over the row of parts, and where its mark is drawn.
    cursor: Cursor,
    mark_x: Spring,
    mark_w: Spring,
    mark_a: Spring,
    /// The Start button's drive gear (round L): it turns with the pointer,
    /// Night Sky Start's open, close and clicks, and a tooth at rest.
    drive: super::drive::Drive,
    /// The Start button pressed (a Press): since when, and when it's let up
    /// (Start's power-on begun), once it is.
    start_press: Option<(Instant, Option<Instant>)>,
    /// A part pressed (a Press): which, since when, and when it's let up (the
    /// button let go), once it is.
    key: Option<(Part, Instant, Option<Instant>)>,
    /// The scale last drawn at, for moves on whole device pixels.
    last_scale: f32,
    /// Where the left button went down, in window DIPs, while it's down.
    held: Option<(f32, f32)>,
    /// The panel open over the bar, which lights the part it came from.
    open: Option<super::panel::PanelKind>,
    /// Windows' Start menu or search is up.
    start_open: bool,
    /// Project Night Sky's Start is open over this bar: it stays up and Start stays lit.
    ours_open: bool,
    /// The tray's arrow turning down while its panel is open.
    arrow: Spring,
    /// A pinned app dropped somewhere new, waiting for the new order: its key and when.
    settling: Option<(String, Instant)>,
    /// The bar's width last drawn, in DIPs, for working out where things were.
    last_vw: f32,
    /// The clock's words and minute, and when they were read: at most once a second.
    clock: (String, String, u32),
    clock_at: Option<Instant>,
    /// The label's words and how wide they are, measured once for each name.
    measured: (String, f32),
    /// The wheel over the wallpaper's part, short of a notch.
    wall_wheel: i32,
    /// The app whose volume was just turned, how it stands, and when.
    heard: Option<Heard>,
    heard_level: Spring,
    heard_a: Spring,
    /// Idle life goes on with battery saver on.
    life_on_battery: bool,
    /// How it's set up: `[dock]`.
    look: Look,
    /// Since when the pointer has been still over the bar: the icon nearest
    /// it breathes after a while, when that's on.
    still_since: Option<Instant>,
}

/// How long the pointer rests before the icon nearest it breathes, and one
/// breath, in real ms; how high it rises, in DIPs.
const BREATHE_AFTER_MS: f32 = 500.0;
const BREATH_MS: f32 = 1400.0;
const BREATH: f32 = 3.0;

/// How high a breathing icon is `ms` after the pointer came to rest: nothing
/// for the first half second, then a slow rise and fall, starting from rest.
fn breath(ms: f32) -> f32 {
    if ms < BREATHE_AFTER_MS {
        return 0.0;
    }
    let t = (ms - BREATHE_AFTER_MS) / BREATH_MS;
    BREATH * 0.5 * (1.0 - (std::f32::consts::TAU * t).cos())
}

/// The Start button pressed by a request: down a frame at least, and up by this
/// long whatever Start does (refused, or slow beyond reason).
const START_HELD_LEAST: std::time::Duration = std::time::Duration::from_millis(17);
const START_HELD_MOST: std::time::Duration = std::time::Duration::from_millis(500);
/// How far the pointer moves with the button down before a pin is being dragged, in DIPs.
const DRAG_DIP: f32 = 8.0;
/// Real ms since `at`: light keeps real time in every feel.
fn press_ms(at: Instant) -> f32 {
    at.elapsed().as_secs_f32() * 1000.0 // real time: a mass move, the feel in its time
}

/// How far a Press is in at `now`: 1 from `down` until it's let `up`, then back
/// up as a Detent (a little past rest, then at rest); 0 at rest. Calm: up at
/// once.
fn depth(down: Instant, up: Option<Instant>, now: Instant) -> f32 {
    let up = match up {
        Some(up) => up.max(down),
        None => return if now >= down { 1.0 } else { 0.0 },
    };
    if now < up {
        return 1.0;
    }
    let back = mass::Move::new(Class::Detent);
    let e = now.duration_since(up).as_secs_f32() * 1000.0; // real time: a mass move, the feel in its time
    if e >= back.ms { 0.0 } else { 1.0 - back.at(e) }
}

/// How high an opening app hops (DIPs).
const HOP: f32 = 7.0;

/// How far a fully swollen icon is lifted out of the bar (DIPs).
const LIFT: f32 = 14.0;

/// How far the lit plate behind an icon reaches past it on each side (DIPs).
const PLATE: f32 = 7.0;

/// How far the plate of an icon `largest` DIPs across, fully swollen, reaches
/// above the top of a bar `bar` DIPs high: lifted from the middle, or pushed
/// up from the bar's bottom edge when it's too big to stand there.
fn above(largest: f32, bar: f32) -> f32 {
    (LIFT + largest / 2.0 + PLATE - bar / 2.0).max(largest + 2.0 * PLATE - bar)
}

/// An opening app's hop: a gravity bounce, two hops at most, the second as high
/// as the first by `HOP_KEEP` squared; each landing squashes the icon by one
/// device pixel for an impact's time (33 ms).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hop {
    /// The first hop's time, real ms (the feel's times on it).
    up: f32,
}

impl Hop {
    fn now() -> Self {
        Self { up: HOP_UP_MS * mass::weight().times }
    }

    /// When it's done: two hops and two landings.
    fn ms(&self) -> f32 {
        self.up * (1.0 + HOP_KEEP) + 2.0 * mass::IMPACT_MS
    }

    /// `ms` in: how high (DIPs), and whether it's landing (squashed).
    fn at(&self, ms: f32) -> (f32, bool) {
        let second = self.up + mass::IMPACT_MS;
        let arc = |t: f32, ms: f32, high: f32| {
            let p = t / ms;
            high * 4.0 * p * (1.0 - p)
        };
        if ms < 0.0 {
            (0.0, false)
        } else if ms < self.up {
            (arc(ms, self.up, HOP), false)
        } else if ms < second {
            (0.0, true)
        } else if ms < second + self.up * HOP_KEEP {
            (arc(ms - second, self.up * HOP_KEEP, HOP * HOP_KEEP * HOP_KEEP), false)
        } else {
            (0.0, ms < self.ms())
        }
    }
}

/// How the dock is set up (`[dock]`): its size, how it swells under the
/// pointer and hops, and what its clicks do. Sizes in DIPs.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub bar: f32,
    pub icon: f32,
    pub cell: f32,
    /// How much bigger the icon under the pointer gets (0.24: a quarter).
    pub swell: f32,
    pub reach: f32,
    pub curve: nightsky_engine::DockCurve,
    /// The share of the growth the neighbours make room for.
    pub room: f32,
    pub breathe: bool,
    pub smoothing: nightsky_engine::DockSmoothing,
    pub start_swells: bool,
    pub hop: f32,
    pub middle: nightsky_engine::DockMiddle,
    /// Ctrl and a middle click ends the app's task.
    pub ctrl_middle_ends: bool,
    /// The wheel over an app turns its volume.
    pub app_volume: bool,
    /// The wallpaper has a part before the clock.
    pub wallpaper: bool,
}

impl Look {
    pub fn of(dock: &nightsky_engine::DockSettings) -> Self {
        Self {
            bar: dock.bar(),
            icon: dock.icon_side(),
            cell: dock.cell_width(),
            swell: dock.swell(),
            reach: dock.reach_dips(),
            curve: dock.falloff(),
            room: dock.room(),
            breathe: dock.breathe,
            smoothing: dock.smooth(),
            start_swells: dock.start_swells(),
            hop: dock.hop_dips(),
            middle: dock.middle_click(),
            ctrl_middle_ends: dock.ctrl_middle_ends,
            app_volume: dock.app_volume,
            wallpaper: dock.wallpaper,
        }
    }

    /// How much an icon `d` DIPs from the pointer swells, 0 to 1 of the most.
    pub fn falloff(&self, d: f32) -> f32 {
        use nightsky_engine::DockCurve;
        let x = (d / self.reach).abs();
        match self.curve {
            // As before: a bell that never quite reaches nothing.
            DockCurve::Bell => (-x * x).exp(),
            DockCurve::Cosine => if x < 1.0 { 0.5 + 0.5 * (std::f32::consts::PI * x).cos() } else { 0.0 },
            DockCurve::Linear => (1.0 - x).max(0.0),
            DockCurve::Exponential => (-2.5 * x).exp(),
        }
    }

    /// The most an icon is ever drawn at, swollen, in DIPs: icons are made
    /// that size, so none is ever scaled up.
    pub fn largest_icon(&self) -> f32 {
        self.icon * (1.0 + self.swell)
    }

    /// How much higher than as it came the tallest swollen icon's plate
    /// reaches above the bar (DIPs): the room for it and the names over it.
    pub fn rise(&self) -> f32 {
        (above(self.largest_icon(), self.bar) - above(ICON * (1.0 + SWELL), BAR)).max(0.0)
    }

    /// Where an icon `side` DIPs across stands at `swell`, its centre's y on
    /// whole device pixels: lifted out of the bar as it swells, and `up` more
    /// as it breathes, but never so low that its plate's foot is below the
    /// bar's `bottom` edge, so a big icon grows upward only. `cy` is the
    /// middle of the bar's well.
    pub fn stands(&self, cy: f32, bottom: f32, swell: f32, side: f32, up: f32, scale: f32) -> f32 {
        let lift = if self.swell > 0.0 { (swell - 1.0) / self.swell * LIFT } else { 0.0 };
        let low = bottom - PLATE - side / 2.0;
        let y = on_pixels((cy - lift).min(low) - up, scale);
        // Rounded to a pixel, never rounded past it.
        if y > low { y - 1.0 / scale } else { y }
    }

    /// The dock's window: room above the bar for swollen icons and names.
    pub fn tall(&self) -> f32 {
        HEAD + self.rise() + 22.0 + self.bar
    }
}

/// The bar's height now, for the panels that stand on it (DIPs, as f32 bits).
static BAR_NOW: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(BAR.to_bits());

/// The bar's height now, in DIPs.
pub fn bar() -> f32 {
    f32::from_bits(BAR_NOW.load(std::sync::atomic::Ordering::Acquire))
}

/// The dock's window height now (DIPs, as f32 bits).
static TALL_NOW: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new((HEAD + 22.0 + BAR).to_bits());

/// The dock's window height now, in DIPs.
pub fn tall() -> f32 {
    f32::from_bits(TALL_NOW.load(std::sync::atomic::Ordering::Acquire))
}

impl Default for Look {
    fn default() -> Self {
        Self::of(&nightsky_engine::DockSettings::default())
    }
}

/// What a middle click on an app does, `ctrl` held or not: another window
/// (as before), its windows closed, or with Ctrl (when that's on) its task
/// ended. Shift and Ctrl+Shift are the left button's.
pub fn middle_command(look: &Look, key: String, ctrl: bool) -> DockCommand {
    use nightsky_engine::DockMiddle;
    match (ctrl && look.ctrl_middle_ends, look.middle) {
        (true, _) => DockCommand::EndTask(key),
        (false, DockMiddle::NewWindow) => DockCommand::NewWindow(key),
        (false, DockMiddle::Close) => DockCommand::MiddleClose(key),
    }
}

/// How loud an app is, in words.
fn heard_words(level: Option<(f32, bool)>) -> String {
    match level {
        Some((_, true)) => "Muted".into(),
        Some((level, _)) => format!("{:.0}%", level * 100.0),
        None => "No sound".into(),
    }
}

/// A rectangle on screen in pixels: (left, top, right, bottom).
pub type Pixels = (i32, i32, i32, i32);

/// Where each dock's bar stands at rest, by screen, in pixels: what a window
/// touching the dock is measured against. Kept by the island as it turns.
static BARS: std::sync::RwLock<Vec<(isize, Pixels)>> = std::sync::RwLock::new(Vec::new());

/// Every dock's bar now, by screen.
pub fn bars() -> Vec<(isize, Pixels)> {
    BARS.read().map(|b| b.clone()).unwrap_or_default()
}

/// The bar of the dock on `screen`, if one is on there.
pub fn bar_on(screen: isize) -> Option<Pixels> {
    BARS.read().ok()?.iter().find(|(s, _)| *s == screen).map(|(_, r)| *r)
}

/// The docks' bars as they stand now; written only when something changed.
pub(super) fn publish_bars(now: Vec<(isize, Pixels)>) {
    if BARS.read().is_ok_and(|b| *b == now) {
        return;
    }
    if let Ok(mut held) = BARS.write() {
        *held = now;
    }
}

/// The Wi-Fi glyph for a signal.
/// The network spot's glyph: Wi-Fi's signal, else the cable, else Bluetooth,
/// which lives in the same panel.
pub fn network_icon(status: &DockStatus) -> &'static str {
    match (status.wifi_on, &status.network) {
        (_, None) if status.wired => "ethernet",
        (Some(_), _) => wifi_icon(status),
        _ => "bluetooth",
    }
}

/// The network spot has something to show: a Wi-Fi radio, a cable, or a
/// Bluetooth radio, whose panel it is too.
pub fn has_network_spot(status: &DockStatus) -> bool {
    status.wifi_on.is_some() || status.wired || status.bluetooth_on.is_some()
}

pub fn wifi_icon(status: &DockStatus) -> &'static str {
    match (status.wifi_on, &status.network) {
        (Some(true), Some((_, q))) if *q >= 75 => "wifi4",
        (Some(true), Some((_, q))) if *q >= 50 => "wifi3",
        (Some(true), Some((_, q))) if *q >= 25 => "wifi2",
        (Some(true), Some(_)) => "wifi1",
        (Some(true), None) => "wifi_none",
        _ => "wifi_off",
    }
}

pub fn volume_icon(status: &DockStatus) -> &'static str {
    super::icons::volume(status.muted, Some(status.volume))
}

/// The battery glyph for a level: Windows' font has one for each tenth.
pub fn battery_icon(percent: u8, charging: bool) -> char {
    let step = (percent as u32 + 5) / 10;
    char::from_u32(if charging { 0xEBAB + step.min(10) } else { 0xEBA0 + step.min(10) }).unwrap_or(' ')
}

impl Dock {
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            on: false,
            cover: Cover::Open,
            game: false,
            reveal: Spring::heavy(0.0),
            pointer: None,
            // The swell follows the pointer as Light.
            x: Spring::mass(0.0, Class::Light),
            swell: Spring::mass(0.0, Class::Light),
            pressed: None,
            lifted: None,
            minute: 0,
            dirty: false,
            clearing: false,
            still: false,
            tray: Vec::new(),
            status: DockStatus::default(),
            resting: None,
            clicked: None,
            panel_open: false,
            slim: false,
            lights: Vec::new(),
            label: Spring::mass(0.0, Class::Light),
            label_x: Spring::mass(0.0, Class::Medium),
            label_w: Spring::mass(64.0, Class::Medium),
            label_text: String::new(),
            cursor: Cursor::default(),
            mark_x: Spring::mass(0.0, Class::Medium),
            mark_w: Spring::mass(40.0, Class::Medium),
            mark_a: Spring::mass(0.0, Class::Light),
            drive: super::drive::Drive::new(),
            start_press: None,
            key: None,
            last_scale: 1.0,
            held: None,
            open: None,
            start_open: false,
            ours_open: false,
            arrow: Spring::mass(0.0, Class::Light),
            settling: None,
            last_vw: 0.0,
            clock: (String::new(), String::new(), u32::MAX),
            clock_at: None,
            measured: (String::new(), 0.0),
            wall_wheel: 0,
            heard: None,
            heard_level: Spring::mass(0.0, Class::Light),
            heard_a: Spring::mass(0.0, Class::Light),
            life_on_battery: false,
            look: Look::default(),
            still_since: None,
        }
    }

    /// `[dock]` changed.
    pub fn set_look(&mut self, look: &Look) {
        use nightsky_engine::DockSmoothing as S;
        if self.look == *look {
            return;
        }
        self.look = look.clone();
        BAR_NOW.store(look.bar.to_bits(), std::sync::atomic::Ordering::Release);
        TALL_NOW.store(look.tall().to_bits(), std::sync::atomic::Ordering::Release);
        // How the swell follows the pointer: Heavy grows as a heavy body.
        let (along, up, down) = match look.smoothing {
            S::Medium => (Class::Medium, Class::Medium, Class::Medium),
            S::Heavy => (Class::Medium, Class::HeavyOpen, Class::HeavyClose),
            S::Light | S::Off => (Class::Light, Class::Light, Class::Light),
        };
        let (x, swell) = (self.x.target, self.swell.target);
        self.x = Spring::mass(self.x.value, along);
        self.swell = Spring::mass_both(self.swell.value, up, down);
        self.x.to(x);
        self.swell.to(swell);
        self.dirty = true;
    }

    /// The swell follows the pointer at once ([dock] smoothing = "off").
    fn sharp(&self) -> bool {
        self.look.smoothing == nightsky_engine::DockSmoothing::Off
    }

    pub fn wanted(&self) -> Vec<String> {
        // Apps in the Sound panel may not be on the bar, but they need icons too.
        let wall = self.look.wallpaper.then(|| self.status.wall.thumb.clone());
        self.slots.iter().map(|s| s.item.icon.clone()).chain(self.status.apps.iter().map(|a| a.path.clone())).chain(wall).filter(|k| !k.is_empty()).collect()
    }

    /// Takes what the app says; true when it's news. Only what shows on the bar
    /// asks for a frame: a terminal's spinning title changes nothing there.
    pub fn apply(&mut self, show: DockShow) -> bool {
        let (news, shows) = match show {
            DockShow::Off => {
                self.on = false;
                self.slots.clear();
                self.tray.clear();
                self.reveal.to(0.0);
                (true, true)
            }
            DockShow::Check(_) | DockShow::Recent(..) | DockShow::Screens(_) | DockShow::Open(_) | DockShow::Toggle(_) => (false, false),
            DockShow::Hit(key, _) => {
                // Sunk and lit as a click would, then back up as a Detent.
                if let Some(i) = self.slots.iter().position(|s| s.item.key == key && !s.leaving) {
                    self.tap(Part::App(i));
                    self.pressed = Some((Part::App(i), Instant::now()));
                }
                // Up for a moment more, then away again if it was.
                if self.lifted.is_some() {
                    self.lifted = Some(Instant::now() + LINGER);
                }
                (false, true)
            }
            DockShow::Lift(_, ms) => {
                let until = Instant::now() + ms + LINGER;
                self.lifted = Some(self.lifted.map_or(until, |was| was.max(until)));
                self.retarget();
                (false, true)
            }
            DockShow::Desktops(desks) => {
                // News for a panel or menu that lists them; the bar itself doesn't change.
                let news = self.status.desks != desks;
                self.status.desks = desks;
                (news, false)
            }
            DockShow::Tray(tray) => {
                let news = self.tray != tray;
                self.tray = tray;
                (news, news)
            }
            DockShow::Status(status) => {
                // The desktops come on their own, and stay.
                let desks = std::mem::take(&mut self.status.desks);
                let mut status = *status;
                status.desks = desks;
                let news = self.status != status;
                self.status = status;
                (news, news)
            }
            DockShow::Volume(level, muted) => {
                let news = (self.status.volume, self.status.muted) != (level, muted);
                self.status.volume = level;
                self.status.muted = muted;
                (news, news)
            }
            DockShow::AppLevel(key, level) => {
                let here = self.slots.iter().any(|s| s.item.key == key && !s.leaving);
                if here {
                    let shown = level.map_or(0.0, |(level, muted)| if muted { 0.0 } else { level });
                    // Another app's: from its own level, not the last one's.
                    if self.heard_a.value < 0.05 || self.heard.as_ref().is_none_or(|(k, ..)| *k != key) {
                        self.heard_level.snap(shown);
                    }
                    self.heard_level.to(shown);
                    self.heard_a.to(1.0);
                    self.heard = Some((key, level, Instant::now()));
                }
                (here, here)
            }
            DockShow::Hidden(cover) => {
                let news = self.cover != cover;
                self.cover = cover;
                self.retarget();
                (news, news)
            }
            DockShow::Game(game) => {
                let news = self.game != game;
                self.game = game;
                self.retarget();
                (news, news)
            }
            DockShow::Items(items) => {
                let (mut news, mut shows) = (!self.on, !self.on);
                self.on = true;
                let before: Vec<String> = self.slots.iter().map(|s| s.item.key.clone()).collect();
                let was = self.drawn_places();
                for slot in &mut self.slots {
                    let leaving = !items.iter().any(|i| i.key == slot.item.key);
                    shows |= leaving != slot.leaving;
                    slot.leaving = leaving;
                    if slot.leaving {
                        slot.presence.to(0.0);
                    }
                }
                let order: Vec<String> = items.iter().map(|i| i.key.clone()).collect();
                for item in items {
                    match self.slots.iter_mut().find(|s| s.item.key == item.key) {
                        Some(slot) => {
                            news |= slot.item != item;
                            shows |= !looks_the_same(&slot.item, &item);
                            slot.lit.to(if item.active { 1.0 } else { 0.0 });
                            slot.running.to(if item.windows.is_empty() { 0.0 } else { 1.0 });
                            if item.flashing && !slot.item.flashing {
                                slot.flash_since = Some(Instant::now());
                            }
                            if !item.flashing {
                                slot.flash_since = None;
                            }
                            slot.flash.to(if item.flashing { 1.0 } else { 0.0 });
                            // Its hop is a bounce that ends by itself (two hops), its
                            // window come or not: never cut off in the air.
                            slot.item = item;
                            slot.leaving = false;
                            slot.presence.to(1.0);
                        }
                        None => {
                            shows = true;
                            self.slots.push(Slot::new(item));
                        }
                    }
                }
                // The bar takes the order it's told: a pin moved, or a new pin
                // between others. What's leaving keeps its place as it goes.
                if self.reorder(&order) {
                    shows = true;
                    self.glide_from(&was);
                    self.settling = None;
                }
                self.reindex(&before);
                self.retarget();
                (news || shows, shows)
            }
        };
        self.dirty |= shows;
        news
    }

    /// Puts the slots in `order` (by key); a slot that's leaving stays after
    /// the one it followed. True if anything moved.
    fn reorder(&mut self, order: &[String]) -> bool {
        let mut last = -1.0;
        let mut ranked: Vec<(f32, usize)> = Vec::with_capacity(self.slots.len());
        for (i, slot) in self.slots.iter().enumerate() {
            let rank = match order.iter().position(|k| *k == slot.item.key) {
                Some(at) if !slot.leaving => at as f32,
                _ => last + 0.5,
            };
            last = rank;
            ranked.push((rank, i));
        }
        let mut sorted = ranked.clone();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        if sorted.iter().map(|r| r.1).eq(ranked.iter().map(|r| r.1)) {
            return false;
        }
        let mut old: Vec<Option<Slot>> = std::mem::take(&mut self.slots).into_iter().map(Some).collect();
        self.slots = sorted.into_iter().filter_map(|(_, i)| old[i].take()).collect();
        true
    }

    /// Where each app is drawn now, by key, along the bar.
    fn drawn_places(&self) -> Vec<(String, f32)> {
        if self.last_vw <= 0.0 {
            return Vec::new();
        }
        let cells = self.at_rest(self.last_vw).0;
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| cells.iter().find(|c| c.part == Part::App(i)).map(|c| (s.item.key.clone(), c.cx + s.shift.value)))
            .collect()
    }

    /// The apps moved along the bar: each glides from where it was drawn.
    fn glide_from(&mut self, was: &[(String, f32)]) {
        if self.last_vw <= 0.0 || motion::calm() {
            for slot in &mut self.slots {
                slot.shift.snap(0.0);
            }
            return;
        }
        let cells = self.at_rest(self.last_vw).0;
        for (i, slot) in self.slots.iter_mut().enumerate() {
            let (Some((_, from)), Some(cell)) = (was.iter().find(|(k, _)| *k == slot.item.key), cells.iter().find(|c| c.part == Part::App(i))) else { continue };
            slot.shift.snap(from - cell.cx);
            slot.shift.to(0.0);
        }
    }

    /// The slots changed order or count: what was kept by a slot's place
    /// (`Part::App(i)`) follows its app, or goes with it.
    fn reindex(&mut self, before: &[String]) {
        let now: Vec<&str> = self.slots.iter().map(|s| s.item.key.as_str()).collect();
        if before.iter().map(String::as_str).eq(now.iter().copied()) {
            return;
        }
        let follow = |part: Part| match part {
            Part::App(i) => before.get(i).and_then(|k| now.iter().position(|n| n == k)).map(Part::App),
            other => Some(other),
        };
        self.pressed = self.pressed.and_then(|(p, at)| follow(p).map(|p| (p, at)));
        self.resting = self.resting.and_then(|(p, at)| follow(p).map(|p| (p, at)));
        self.clicked = self.clicked.and_then(follow);
        self.key = self.key.and_then(|(p, down, up)| follow(p).map(|p| (p, down, up)));
        let lights = std::mem::take(&mut self.lights);
        self.lights = lights.into_iter().filter_map(|(p, l)| follow(p).map(|p| (p, l))).collect();
    }

    /// The parts that are lit: under the pointer, under the dial, the one whose
    /// panel is open, and Start while either Start is up.
    fn relight(&mut self) {
        let mut on: Vec<Part> = Vec::new();
        on.extend(self.resting.map(|(p, _)| p));
        if self.last_vw > 0.0 {
            on.extend(self.dial_part(self.last_vw));
        }
        on.extend(self.open_part());
        if self.start_open || self.ours_open {
            on.push(Part::Start);
        }
        // The pointer or the dial on Start turns its gear a tooth.
        let hot = self.resting.is_some_and(|(p, _)| p == Part::Start) || (self.last_vw > 0.0 && self.dial_part(self.last_vw) == Some(Part::Start));
        self.drive.set_hot(hot, Instant::now());
        for (part, light) in &mut self.lights {
            light.to(if on.contains(part) { 1.0 } else { 0.0 });
        }
        for part in on {
            if !self.lights.iter().any(|(p, _)| *p == part) {
                let mut light = Spring::mass(0.0, Class::Light);
                light.to(1.0);
                self.lights.push((part, light));
            }
        }
        let arrow = matches!(self.open, Some(super::panel::PanelKind::Tray | super::panel::PanelKind::NightSky));
        self.arrow.to(if arrow { 1.0 } else { 0.0 });
        self.dirty = true;
    }

    /// The part whose panel is open.
    fn open_part(&self) -> Option<Part> {
        use super::panel::PanelKind as P;
        Some(match self.open.as_ref()? {
            P::Tray | P::NightSky => Part::Arrow,
            P::Links => Part::Wifi,
            P::Sound | P::Quick => Part::Sound,
            P::Power => Part::Power,
            P::Calendar => Part::Clock,
            P::Wallpaper => Part::Wallpaper,
            P::App(key) | P::Preview(key) => Part::App(self.slots.iter().position(|s| s.item.key == *key)?),
            _ => return None,
        })
    }

    /// The panel open over this bar, if one is.
    pub fn set_open(&mut self, open: Option<&super::panel::PanelKind>) {
        if self.open.as_ref() != open {
            self.open = open.cloned();
            self.relight();
        }
    }

    /// Windows' Start menu or search came up, or went.
    pub fn set_start_open(&mut self, open: bool) {
        if self.start_open != open {
            self.start_open = open;
            self.relight();
        }
    }

    /// Project Night Sky's Start turned its shaft to `shaft` teeth: the Start button's
    /// drive gear turns with it, a tooth a click, eased out over the click
    /// (every frame, nothing on twos), with the pawl lifting over each tooth.
    /// In Calm it jumps.
    pub fn set_shaft(&mut self, shaft: i32) {
        self.drive.set_shaft(shaft, Instant::now());
    }

    /// Project Night Sky's Start over this bar began its power-on at `at` (its first
    /// composed frame; none yet): the gear drives the machine up from then on
    /// the cut's own move, so it stops on Start's lock-on frame, the impact's;
    /// and the button pressed comes back up.
    pub fn set_powered(&mut self, at: Option<Instant>) {
        if let (true, Some(at)) = (self.ours_open, at) {
            self.drive.set_open(true, at);
            self.let_start_up(at);
        }
    }

    /// Start was asked to open or to close (by the dial, the Win key, the pipe
    /// or a click): the Start button shows its press on the very next frame,
    /// before Start's open work (answer first). It stays down until Start's
    /// power-on begins, or comes back at once if it doesn't.
    pub fn answer_start(&mut self) {
        if !self.start_press.is_some_and(|(_, up)| up.is_none()) {
            self.start_press = Some((Instant::now(), None));
        }
        self.dirty = true;
    }

    /// A part pressed without being held (the dial): down a frame, then up.
    fn tap(&mut self, part: Part) {
        let now = Instant::now();
        if !self.key.is_some_and(|(p, _, up)| p == part && up.is_none()) {
            self.key = Some((part, now, Some(now + START_HELD_LEAST)));
        }
    }

    /// The held part comes back up from `at` on, held down a frame at least.
    fn let_key_up(&mut self, at: Instant) {
        if let Some((part, down, None)) = self.key {
            self.key = Some((part, down, Some(at.max(down + START_HELD_LEAST))));
        }
    }

    /// How far `part` is pressed in at `now`: held or tapped, and the Start
    /// button asked to open Start, whichever is further in.
    fn pressed_in(&self, part: Part, now: Instant) -> f32 {
        let key = match self.key {
            Some((p, down, up)) if p == part => depth(down, up, now),
            _ => 0.0,
        };
        if part == Part::Start { key.max(self.start_pressed(now)) } else { key }
    }

    /// A pressed part is down, or on its way back up.
    fn key_moving(&self, now: Instant) -> bool {
        self.key.is_some_and(|(_, down, up)| up.is_none_or(|up| now < super::drive::after(up.max(down), mass::Move::new(Class::Detent).ms)))
    }

    /// The Start button comes back up from `at` on, held down a frame at least.
    fn let_start_up(&mut self, at: Instant) {
        if let Some((down, None)) = self.start_press {
            self.start_press = Some((down, Some(at.max(down + START_HELD_LEAST).min(down + START_HELD_MOST))));
            self.dirty = true;
        }
    }

    /// How far the Start button is pressed in at `now`: 1 down, then back
    /// up as a Detent (a little past rest, then at rest); 0 at rest.
    fn start_pressed(&self, now: Instant) -> f32 {
        let Some((down, up)) = self.start_press else { return 0.0 };
        // Asked, and Start never began (refused, or a close): up all the same.
        depth(down, Some(up.unwrap_or(down + START_HELD_MOST)), now)
    }

    /// The Start button is pressed in, or on its way back up.
    fn start_press_moving(&self, now: Instant) -> bool {
        self.start_press.is_some_and(|(down, up)| {
            let up = up.unwrap_or(down + START_HELD_MOST);
            now < super::drive::after(up, super::mass::Move::new(super::mass::Class::Detent).ms)
        })
    }

    /// Project Night Sky's Start opened over this bar, or went. While it's open the bar
    /// stays up, even with a maximised window, so the sheet has it to stand on.
    /// True when it has just opened: whatever the bar shows over the sheet
    /// (a preview of an app's windows) is to be put away.
    pub fn set_ours_open(&mut self, open: bool) -> bool {
        if self.ours_open == open {
            return false;
        }
        self.ours_open = open;
        // The gear drives the machine half a turn back as it goes, at once;
        // up as it opens, once Start's power-on has begun ([`Dock::set_powered`]).
        if open {
            self.drive.unshaft();
        } else {
            self.drive.set_open(false, Instant::now());
            self.let_start_up(Instant::now());
        }
        self.label.to(if self.labelled(self.panel_open) { 1.0 } else { 0.0 });
        self.relight();
        self.retarget();
        open
    }

    /// The left button is down on the bar at `at` (window DIPs), or it's up.
    pub fn set_held(&mut self, at: Option<(f32, f32)>, vw: f32) {
        if at == self.held {
            return;
        }
        let was = self.held;
        self.held = at;
        let part = at.and_then(|(x, _)| self.part_at(vw, x));
        // Held down, it's a Press: down on the next frame; let go, back up as a Detent.
        let now = Instant::now();
        match part {
            Some(part) => self.key = Some((part, now, None)),
            None => self.let_key_up(now),
        }
        self.dirty = true;
        // Let go of a pin being dragged: it goes to its new place and waits
        // there for the new order.
        if let (Some(from), None) = (was, at) {
            if let Some((i, x)) = self.drag_of(from, vw) {
                let dest = self.drag_dest(i, x, vw);
                if let Some(slot) = self.slots.get_mut(i) {
                    slot.shift.to(dest);
                    self.settling = Some((slot.item.key.clone(), Instant::now()));
                }
            }
        }
        self.dirty = true;
    }

    /// A pinned app being dragged from `from`: its slot and where the pointer is.
    fn drag_of(&self, from: (f32, f32), vw: f32) -> Option<(usize, f32)> {
        let (x, _) = self.pointer?;
        if (x - from.0).abs() < DRAG_DIP || self.slim {
            return None;
        }
        let Some(Part::App(i)) = self.part_at(vw, from.0) else { return None };
        self.slots.get(i).filter(|s| s.item.pinned).map(|_| (i, x))
    }

    /// The pinned apps' places at rest: (slot, centre, width).
    fn pinned_places(&self, vw: f32) -> Vec<(usize, f32, f32)> {
        let cells = self.at_rest(vw).0;
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.item.pinned && !s.leaving)
            .filter_map(|(i, _)| cells.iter().find(|c| c.part == Part::App(i)).map(|c| (i, c.cx, c.w)))
            .collect()
    }

    /// How far the dragged slot `i` has to go from its place to where `x` drops it.
    fn drag_dest(&self, i: usize, x: f32, vw: f32) -> f32 {
        let places = self.pinned_places(vw);
        let Some(&(_, own, _)) = places.iter().find(|(j, ..)| *j == i) else { return 0.0 };
        let target = places.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map_or(own, |p| p.1);
        target - own
    }

    /// While a pin is dragged it rides on the pointer and the pins it passes
    /// step aside; dropped, it waits in its new place for the new order.
    fn follow_drag(&mut self, vw: f32) {
        let dragging = self.held.and_then(|from| self.drag_of(from, vw));
        let settling = self.settling.as_ref().filter(|(_, at)| motion::feel().ms(at.elapsed().as_secs_f32() * 1000.0) < SETTLE_MS).map(|(k, _)| k.clone());
        if self.settling.is_some() && settling.is_none() {
            self.settling = None;
            for slot in &mut self.slots {
                slot.shift.to(0.0);
            }
        }
        let (moving, x) = match (dragging, &settling) {
            (Some((i, x)), _) => (i, Some(x)),
            (None, Some(key)) => match self.slots.iter().position(|s| s.item.key == *key) {
                Some(i) => (i, None),
                None => return,
            },
            _ => return,
        };
        let places = self.pinned_places(vw);
        let Some(&(_, own, w)) = places.iter().find(|(j, ..)| *j == moving) else { return };
        let dest = own + x.map_or_else(|| self.slots[moving].shift.target, |x| self.drag_dest(moving, x, vw));
        if let Some(x) = x {
            // It rides on the pointer, along the pins.
            let (lo, hi) = (places.first().map_or(own, |p| p.1), places.last().map_or(own, |p| p.1));
            self.slots[moving].shift.snap(x.clamp(lo, hi) - own);
        }
        for &(j, cx, _) in &places {
            if j == moving {
                continue;
            }
            let aside = if own < dest && cx > own && cx <= dest + 0.5 {
                -w
            } else if dest < own && cx < own && cx >= dest - 0.5 {
                w
            } else {
                0.0
            };
            self.slots[j].shift.to(aside);
        }
        self.dirty = true;
    }

    fn retarget(&mut self) {
        let hidden = self.cover != Cover::Open;
        let lifted = self.lifted.is_some() && !self.gone_for_good();
        let up = if self.on && (!(hidden || self.game) || self.pointer.is_some() || self.dialled() || lifted || ((self.panel_open || self.ours_open) && !self.game)) { 1.0 } else { 0.0 };
        // With reduced motion it comes and goes without the slide.
        if motion::calm() {
            self.clearing |= up == 0.0 && self.reveal.value > 0.0;
            self.reveal.snap(up);
        } else if lifted && up == 1.0 && self.reveal.value < 0.5 {
            // Up for a window flying in or out: a Light move, quick from its
            // first frame and eased out, so the icon is there well before
            // the window lands. It starts from just under the screen's edge
            // (the 8 DIPs below are only margin), so its first frame shows.
            let edge = 8.0 / (self.look.bar + 8.0);
            if self.reveal.value < edge {
                self.reveal.snap(edge);
            }
            self.reveal.move_as(up, Some(Class::Light));
        } else {
            self.reveal.to(up);
        }
    }

    /// Its window comes down. A window over a game, however small and clear,
    /// stops the game going straight to the screen, which costs it latency and
    /// flipping tear-free. The dial can bring it back, so nothing here has to wait
    /// for a pointer.
    pub fn off_screen(&self) -> bool {
        self.gone_for_good() && self.away()
    }

    /// A game or a full-screen window has the screen: nothing of the dock is
    /// left at its edge once it's going.
    fn gone_for_good(&self) -> bool {
        self.game || self.cover == Cover::FullScreen
    }

    /// The dial is on it.
    fn dialled(&self) -> bool {
        self.cursor.at().is_some()
    }

    /// The dial takes the bar, which comes up if it was away.
    pub fn nav_start(&mut self) {
        self.cursor.start();
        self.retarget();
        self.relight();
    }

    pub fn nav_stop(&mut self) {
        self.cursor.stop();
        self.retarget();
        self.relight();
    }

    /// The parts the dial can get to, in the row's order. Wi-Fi isn't there on a
    /// PC that has none.
    fn stops(&self, vw: f32) -> Vec<Cell> {
        self.at_rest(vw).0.into_iter().filter(|c| c.part != Part::Wifi || has_network_spot(&self.status)).collect()
    }

    /// One notch: the highlight moves along the bar.
    pub fn nav_turn(&mut self, right: bool, vw: f32) {
        if self.cursor.turn(right, self.stops(vw).len()) != Turned::Nothing {
            self.last_vw = vw;
            self.relight();
        }
    }

    /// A click on what's highlighted. An app with windows shows them, as the
    /// pointer resting on it does: each is a click away from there.
    pub fn nav_click(&mut self, vw: f32) -> Option<Press> {
        let stops = self.stops(vw);
        let cell = stops.get(self.cursor.at()?)?;
        if let Part::App(i) = cell.part {
            let item = &self.slots.get(i)?.item;
            if !item.windows.is_empty() {
                let press = Press::Panel(super::panel::PanelKind::Preview(item.key.clone()), cell.cx);
                self.pressed = Some((cell.part, Instant::now()));
                self.tap(cell.part);
                self.dirty = true;
                return Some(press);
            }
        }
        match self.press_part(Some(cell.part), cell.cx, Button::Left) {
            Some(Press::Command(DockCommand::Start { screen, .. })) => Some(Press::Command(DockCommand::Start { screen, dial: true })),
            press => press,
        }
    }

    /// The menu key on what's highlighted: what a right-click there opens.
    pub fn nav_menu(&mut self, vw: f32) -> Option<Press> {
        let stops = self.stops(vw);
        let cell = stops.get(self.cursor.at()?)?;
        self.press_part(Some(cell.part), cell.cx, Button::Right)
    }

    /// What the highlight is on.
    fn dial_part(&self, vw: f32) -> Option<Part> {
        Some(self.stops(vw).get(self.cursor.at()?)?.part)
    }

    /// The pointer moved over the bar (`None`: it left).
    pub fn set_pointer(&mut self, at: Option<(f32, f32)>, vw: f32) {
        if at == self.pointer {
            return;
        }
        let sharp = self.sharp();
        match at {
            Some((x, _)) => {
                // Coming back while it's still settling, it carries on from there.
                if sharp || (self.pointer.is_none() && self.swell.value < 0.05) {
                    self.x.snap(x);
                } else {
                    self.x.to(x);
                }
                let swell = if motion::calm() { 0.0 } else { 1.0 };
                if sharp { self.swell.snap(swell) } else { self.swell.to(swell) }
            }
            None if sharp => self.swell.snap(0.0),
            None => self.swell.to(0.0),
        }
        self.pointer = at;
        self.still_since = at.map(|_| Instant::now());
        let on = at.and_then(|(x, _)| self.part_at(vw, x));
        if self.clicked.is_some() && self.clicked != on {
            self.clicked = None;
        }
        if self.resting.map(|(p, _)| p) != on {
            self.resting = on.map(|p| (p, Instant::now()));
            self.label.to(if self.labelled(self.panel_open) { 1.0 } else { 0.0 });
            self.last_vw = vw;
            self.relight();
        }
        self.follow_drag(vw);
        self.retarget();
    }

    /// Whether a part's name shows over the bar: the pointer or the dial is on
    /// one, and nothing stands in the room above the bar where names go: a
    /// panel of its own (`hushed`), or Project Night Sky's Start standing on the bar.
    fn labelled(&self, hushed: bool) -> bool {
        (self.resting.is_some() || self.dialled()) && !hushed && !self.ours_open
    }

    /// Keeps the name down while a panel is open above it.
    pub fn hush(&mut self, hushed: bool) {
        self.label.to(if self.labelled(hushed) { 1.0 } else { 0.0 });
        // A panel of its own is open: the bar stays up under it, as the
        // taskbar does under its flyouts.
        if self.panel_open != hushed {
            self.panel_open = hushed;
            self.retarget();
        }
    }

    pub fn hovering(&self) -> bool {
        self.pointer.is_some()
    }

    /// An app the pointer has rested on, with where it is.
    pub fn rested(&self, vw: f32) -> Option<(String, f32)> {
        let (Part::App(i), since) = self.resting? else { return None };
        // Project Night Sky's Start stands on the bar: nothing comes up over it.
        if self.ours_open || since.elapsed().as_millis() < PREVIEW_MS || self.clicked == Some(Part::App(i)) || self.held.is_some() || self.settling.is_some() {
            return None;
        }
        let slot = self.slots.get(i)?;
        if slot.item.windows.is_empty() {
            return None;
        }
        let cx = self.at_rest(vw).0.iter().find(|c| c.part == Part::App(i))?.cx;
        Some((slot.item.key.clone(), cx))
    }

    /// Each app's icon where it stands at rest, in window DIPs, even while
    /// the bar has slid away: its key, its windows and the square it's drawn
    /// in. Windows fly into their icon there as they minimize.
    pub fn icon_places(&self, form: Form, vw: f32, vh: f32) -> Vec<(String, Vec<isize>, D2D_RECT_F)> {
        if !self.on {
            return Vec::new();
        }
        let (cells, _, total) = self.at_rest(vw);
        let r = self.body(vw, vh, form, total);
        let drop = self.drop();
        let r = D2D_RECT_F { top: r.top - drop, bottom: r.bottom - drop, ..r };
        // The well, as it's drawn: in the bar turned over.
        let w = form::well_rect(form, r);
        let cy = r.top + r.bottom - (w.top + w.bottom) / 2.0;
        cells
            .iter()
            .filter_map(|c| {
                let Part::App(i) = c.part else { return None };
                let slot = self.slots.get(i).filter(|s| !s.leaving)?;
                let half = self.look.icon.min(c.w.max(12.0)) / 2.0;
                Some((slot.item.key.clone(), slot.item.windows.iter().map(|w| w.0).collect(), rect(c.cx - half, cy - half, half * 2.0, half * 2.0)))
            })
            .collect()
    }

    pub fn item(&self, key: &str) -> Option<&DockItem> {
        self.slots.iter().map(|s| &s.item).find(|i| i.key == key)
    }

    /// Slid away: there's nothing to see, so nothing's worth a frame.
    fn away(&self) -> bool {
        self.reveal.value < 0.01 && self.reveal.target < 0.5
    }

    /// An app is still pulsing for attention, which takes every frame.
    fn pulsing(&self) -> bool {
        !self.away() && !motion::calm() && self.slots.iter().any(|s| s.item.flashing && s.pulsing())
    }

    /// An app is hopping as it opens.
    fn hopping(&self) -> bool {
        self.look.hop > 0.0 && !self.away() && self.slots.iter().any(|s| s.hopping().is_some())
    }

    /// The icon under a still pointer breathes ([dock] breathe), Calm aside.
    fn breathing(&self) -> bool {
        self.look.breathe && self.still_since.is_some() && !self.away() && !motion::calm()
    }

    /// How high the breathing icon is now, in DIPs.
    fn breath_now(&self) -> f32 {
        if !self.breathing() {
            return 0.0;
        }
        self.still_since.map_or(0.0, |at| breath(motion::feel().ms(at.elapsed().as_secs_f32() * 1000.0)))
    }

    /// How long nothing here needs a look, in ms: the Start gear's next
    /// frame or idle tooth among them, so at rest it asks for no frame.
    pub fn rest_ms(&self) -> u32 {
        let now = Instant::now();
        let mut wake = if self.hovering() { 60 } else { until_next_minute() };
        if let Some(ms) = self.drive.next_ms(now) {
            wake = wake.min(ms);
        }
        if self.idles() {
            if let Some(ms) = self.drive.idle_wake_ms(now) {
                wake = wake.min(ms.max(1));
            }
        }
        if self.pulsing() || self.hopping() || self.breathing() { wake.min(16) } else { wake }
    }

    /// The Start gear ticks a tooth at rest here: the main screen's dock,
    /// on and in view. (Battery saver and the PC untouched are asked when one's due.)
    fn idles(&self) -> bool {
        self.on && !self.slim && !self.away()
    }

    /// Something has to be drawn.
    pub fn moving(&self) -> bool {
        self.moves() || (!self.away() && self.drive.wants_frame(Instant::now()))
    }

    /// Something besides the Start gear's own turning has to be drawn.
    fn moves(&self) -> bool {
        // Lifted for a flight: stepped until it's let go (a second or so).
        if self.lifted.is_some() {
            return true;
        }
        if self.away() {
            return self.clearing || !self.reveal.settled();
        }
        // A click's light, decaying.
        let pressed = self.pressed.as_ref().is_some_and(|(_, at)| press_ms(*at) < mass::LIGHT_CUT_MS);
        // The scan and the brackets coming in round what's under the pointer.
        let arriving = self.resting.is_some_and(|(_, at)| at.elapsed().as_secs_f32() * 1000.0 < hover_ms()); // real time: a mass move
        let lights = self.lights.iter().any(|(_, l)| !l.settled());
        let label = !self.label.settled() || !self.label_x.settled() || !self.label_w.settled();
        let marks = !self.mark_x.settled() || !self.mark_w.settled() || !self.mark_a.settled();
        let own = self.start_press_moving(Instant::now()) || self.key_moving(Instant::now()) || !self.arrow.settled() || self.settling.is_some() || self.heard.is_some();
        self.dirty || pressed || arriving || lights || label || marks || own || self.pulsing() || self.hopping() || self.breathing() || !self.reveal.settled() || !self.x.settled() || !self.swell.settled() || self.slots.iter().any(|s| !s.settled())
    }

    /// A frame has been drawn, and what it owed is paid.
    fn finished_frame(&mut self) {
        self.dirty = false;
        self.clearing = false;
        self.still = false;
    }

    /// Draws again (the theme changed).
    pub fn repaint(&mut self) {
        self.dirty = true;
    }

    /// The clock's words, read again at most once a second.
    fn read_clock(&mut self) {
        if self.clock_at.is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(1)) {
            self.clock = minute_now();
            self.clock_at = Some(Instant::now());
        }
    }

    /// Asks for a frame when the clock changes, and turns the Start gear a
    /// tooth when one's due at rest: not on battery saver (unless idle life
    /// is kept on it), and not once the PC has been untouched for 5 minutes.
    pub fn tick(&mut self) {
        if !self.on {
            return;
        }
        self.read_clock();
        if self.clock.2 != self.minute {
            self.dirty = true;
        }
        if self.idles() {
            let on_battery = self.life_on_battery;
            self.drive.idle(Instant::now(), || if !on_battery && nightsky_win::power::saver_on() { u32::MAX } else { nightsky_win::input::idle_ms() });
        }
    }

    /// Idle life goes on with battery saver on (`[start] lively_on_battery`).
    pub fn set_life_on_battery(&mut self, on: bool) {
        self.life_on_battery = on;
    }

    pub fn step(&mut self, dt: f32) {
        // Asked before anything steps: what settles in this one is still to be drawn.
        self.still = !self.moves() && !self.clearing;
        if self.lifted.is_some_and(|until| Instant::now() >= until) {
            self.lifted = None;
            self.retarget();
        }
        self.reveal.step(dt);
        self.x.step(dt);
        self.swell.step(dt);
        self.label.step(dt);
        self.label_x.step(dt);
        self.label_w.step(dt);
        self.mark_x.step(dt);
        self.mark_w.step(dt);
        self.mark_a.step(dt);
        self.arrow.step(dt);
        if self.heard.as_ref().is_some_and(|(.., at)| at.elapsed() > HEARD) {
            self.heard_a.to(0.0);
            if self.heard_a.settled() {
                self.heard = None;
                self.dirty = true;
            }
        }
        self.heard_level.step(dt);
        self.heard_a.step(dt);
        if !self.key_moving(Instant::now()) {
            self.key = None;
        }
        for slot in &mut self.slots {
            slot.presence.step(dt);
            slot.lit.step(dt);
            slot.shift.step(dt);
            slot.running.step(dt);
            slot.flash.step(dt);
            if slot.hop.is_some() && slot.hopping().is_none() {
                slot.hop = None;
            }
        }
        for (_, light) in &mut self.lights {
            light.step(dt);
        }
        self.lights.retain(|(_, l)| l.target > 0.5 || l.value > 0.01);
        let before: Vec<String> = self.slots.iter().map(|s| s.item.key.clone()).collect();
        self.slots.retain(|s| !s.leaving || s.presence.value > 0.02);
        self.reindex(&before);
    }

    /// How far `part`'s plate has come up.
    fn light_of(&self, part: Part) -> f32 {
        self.lights.iter().find(|(p, _)| *p == part).map_or(0.0, |(_, l)| clamp01(l.value))
    }

    /// Every part's place, left to right. What's under the pointer takes room
    /// from its neighbours: the bar itself, and the clock on it, never move.
    fn layout(&self, vw: f32) -> (Vec<Cell>, f32, f32) {
        self.row(vw, self.swell.value)
    }

    /// The row at rest, which never moves under the pointer.
    fn at_rest(&self, vw: f32) -> (Vec<Cell>, f32, f32) {
        self.row(vw, 0.0)
    }

    fn row(&self, vw: f32, growth: f32) -> (Vec<Cell>, f32, f32) {
        // Start, then the apps: each with the room it takes. Virtual desktops
        // take none: the island names the one you go to.
        let look = &self.look;
        let mut row: Vec<(Part, f32)> = vec![(Part::Start, look.cell)];
        row.extend(self.slots.iter().enumerate().map(|(i, s)| (Part::App(i), look.cell * clamp01(s.presence.value))));
        let (_, tail) = self.system();
        // On a screen too narrow for them all, apps close up: the system end stays.
        let whole: f32 = row.iter().map(|(_, w)| w).sum();
        let k = ((vw - tail - 40.0) / whole.max(1.0)).clamp(0.2, 1.0);
        let base = whole * k;
        let mut at = (vw - base - tail) / 2.0;
        let swell = |part: Part, centre: f32| if part == Part::Start && !look.start_swells { 1.0 } else { 1.0 + look.swell * growth * look.falloff(centre - self.x.value) };
        let mut cells: Vec<Cell> = Vec::with_capacity(row.len() + 6);
        let mut wide = 0.0;
        for (part, room) in row {
            let width = room * k;
            let s = swell(part, at + width / 2.0);
            // The neighbours make room for this share of the growth.
            let grown = 1.0 + (s - 1.0) * look.room;
            cells.push(Cell { part, cx: 0.0, w: width * grown, swell: s, fit: width * s });
            wide += width * grown;
            at += width;
        }
        let x0 = (vw - base - tail) / 2.0;
        let mut x = x0;
        for cell in &mut cells {
            cell.w *= base / wide;
            cell.fit *= base / wide;
            cell.cx = x + cell.w / 2.0;
            x += cell.w;
        }
        for &(part, w) in self.system().0 {
            cells.push(Cell { part, cx: x + w / 2.0, w, swell: 1.0, fit: w });
            x += w;
        }
        (cells, x0, base + tail)
    }

    /// The bar where it stands when it's fully up, in window DIPs: what Start
    /// stands on, even while the bar has slid away (it comes back with Start).
    pub fn bar_at_rest(&self, form: Form, vw: f32, vh: f32) -> D2D_RECT_F {
        let (_, _, total) = self.at_rest(vw);
        let r = self.body(vw, vh, form, total);
        let drop = self.drop();
        D2D_RECT_F { top: r.top - drop, bottom: r.bottom - drop, ..r }
    }

    /// The bar at rest on screen, in pixels, in its window at `p`; none while
    /// it's off.
    pub(super) fn screen_bar(&self, form: Form, p: &super::place::Place) -> Option<Pixels> {
        if !self.on {
            return None;
        }
        let r = self.bar_at_rest(form, p.w as f32 / p.scale, p.h as f32 / p.scale);
        let px = |d: f32, o: i32| o + (d * p.scale).round() as i32;
        Some((px(r.left, p.x), px(r.top, p.y), px(r.right, p.x), px(r.bottom, p.y)))
    }

    /// The pointer is over the Start button.
    pub fn on_start(&self, vw: f32) -> bool {
        self.pointer.is_some_and(|(x, _)| self.part_at(vw, x) == Some(Part::Start))
    }

    fn part_at(&self, vw: f32, x: f32) -> Option<Part> {
        self.at_rest(vw).0.iter().find(|c| (x - c.cx).abs() <= c.w / 2.0).map(|c| c.part)
    }

    /// How far below its place the bar is (DIPs, on whole device pixels):
    /// coming up as a Heavy open, a pixel above its place at the impact and
    /// back 33 ms later; going down as a Heavy close.
    fn drop(&self) -> f32 {
        let raw = (1.0 - self.reveal.value.min(1.0)) * (self.look.bar + 8.0);
        on_pixels(raw, self.last_scale) - self.reveal.impact_px() / self.last_scale
    }

    /// The body, in window DIPs.
    fn body(&self, vw: f32, vh: f32, form: Form, total: f32) -> D2D_RECT_F {
        let c = form::chrome(form);
        let w = total + c.left + c.right + 8.0;
        let drop = self.drop();
        let gap = if form::docked(form) { 0.0 } else { 8.0 };
        rect((vw - w) / 2.0, vh - self.look.bar - gap + drop, w, self.look.bar)
    }

    /// A click on the bar's window, at (x, y) in a window `vw` by `vh`. Above the
    /// bar and what rises out of it there's only clear window, kept for labels.
    #[cfg(test)]
    pub fn press(&mut self, vw: f32, vh: f32, at: (f32, f32), button: Button) -> Option<Press> {
        self.press_with(vw, vh, at, button, Mods::default())
    }

    /// Makes this another screen's dock.
    pub fn set_slim(&mut self) {
        self.slim = true;
        self.dirty = true;
    }

    /// The parts after the apps, and how much room they take.
    fn system(&self) -> (&'static [(Part, f32)], f32) {
        const FULL: [(Part, f32); 6] = [(Part::Arrow, ARROW), (Part::Wifi, SYSTEM), (Part::Sound, SYSTEM), (Part::Power, SYSTEM), (Part::Clock, CLOCK), (Part::Desktop, SLIVER)];
        const SLIM: [(Part, f32); 2] = [(Part::Clock, CLOCK), (Part::Desktop, SLIVER)];
        // With the wallpaper's part, just before the clock.
        const FULL_WALL: [(Part, f32); 7] = [(Part::Arrow, ARROW), (Part::Wifi, SYSTEM), (Part::Sound, SYSTEM), (Part::Power, SYSTEM), (Part::Wallpaper, WALL), (Part::Clock, CLOCK), (Part::Desktop, SLIVER)];
        const SLIM_WALL: [(Part, f32); 3] = [(Part::Wallpaper, WALL), (Part::Clock, CLOCK), (Part::Desktop, SLIVER)];
        match (self.slim, self.look.wallpaper) {
            (true, false) => (&SLIM, CLOCK + SLIVER),
            (true, true) => (&SLIM_WALL, WALL + CLOCK + SLIVER),
            (false, false) => (&FULL, ARROW + SYSTEM * 3.0 + CLOCK + SLIVER),
            (false, true) => (&FULL_WALL, ARROW + SYSTEM * 3.0 + WALL + CLOCK + SLIVER),
        }
    }

    /// The app under `x` (window x, in DIPs), by key.
    pub fn app_at(&self, vw: f32, x: f32) -> Option<String> {
        match self.part_at(vw, x) {
            Some(Part::App(i)) => self.slots.get(i).map(|s| s.item.key.clone()),
            _ => None,
        }
    }

    /// A pinned app dragged along the bar, from `from` to `to` (window x, in
    /// DIPs): it goes to that place among the pinned apps, as on the taskbar.
    pub fn moved(&mut self, vw: f32, from: f32, to: f32) -> Option<DockCommand> {
        let Some(Part::App(i)) = self.part_at(vw, from) else { return None };
        let item = &self.slots.get(i)?.item;
        // Pins are the main screen's to order.
        if !item.pinned || self.slim {
            return None;
        }
        let pinned: Vec<usize> = self.slots.iter().enumerate().filter(|(_, s)| s.item.pinned).map(|(j, _)| j).collect();
        let place = match self.part_at(vw, to) {
            Some(Part::App(j)) => pinned.iter().position(|p| *p == j).unwrap_or(pinned.len().saturating_sub(1)),
            _ if to < from => 0,
            _ => pinned.len().saturating_sub(1),
        };
        Some(DockCommand::MovePin(item.key.clone(), place))
    }

    /// A click with keys held: Shift opens another window, Ctrl+Shift opens
    /// the app as administrator, as on the taskbar.
    pub fn press_with(&mut self, vw: f32, vh: f32, (x, y): (f32, f32), button: Button, mods: Mods) -> Option<Press> {
        if y < vh - self.look.bar - 8.0 - RISE {
            return None;
        }
        let part = self.part_at(vw, x);
        let cx = part.and_then(|p| self.at_rest(vw).0.iter().find(|c| c.part == p).map(|c| c.cx)).unwrap_or(x);
        if let (Some(Part::App(i)), Button::Left, true) = (part, button, mods.shift) {
            let slot = self.slots.get_mut(i)?;
            slot.hop = Some(Instant::now());
            let key = slot.item.key.clone();
            self.pressed = part.map(|p| (p, Instant::now()));
            self.clicked = part;
            self.dirty = true;
            return Some(Press::Command(if mods.ctrl { DockCommand::RunAsAdmin(key) } else { DockCommand::NewWindow(key) }));
        }
        if let (Some(Part::App(i)), Button::Middle) = (part, button) {
            let key = self.slots.get(i)?.item.key.clone();
            let command = if mods.shift && !mods.ctrl && self.look.app_volume { DockCommand::AppHush(key) } else { middle_command(&self.look, key, mods.ctrl) };
            // Pressed and lit as any click; only a new window hops.
            let hop = self.slots.get(i)?.hop;
            let press = self.press_part(part, cx, button);
            if !matches!(command, DockCommand::NewWindow(_)) {
                if let Some(slot) = self.slots.get_mut(i) {
                    slot.hop = hop;
                }
            }
            return press.map(|_| Press::Command(command));
        }
        self.press_part(part, cx, button)
    }

    /// A key's press on the part that opens `kind` (the clock, for the
    /// calendar): it lights as a click does. None when no part opens it, or
    /// it isn't on the bar.
    pub fn press_for(&mut self, kind: &super::panel::PanelKind, vw: f32) -> Option<Press> {
        let (part, button) = match kind {
            super::panel::PanelKind::Calendar => (Part::Clock, Button::Left),
            // Quick Settings opens over the system icons' middle, the speaker,
            // as a right click on it does.
            super::panel::PanelKind::Quick => (Part::Sound, Button::Right),
            _ => return None,
        };
        let cx = self.at_rest(vw).0.iter().find(|c| c.part == part)?.cx;
        self.press_part(Some(part), cx, button)
    }

    /// What a press on `part` does, at `cx` along the bar, whatever pressed it.
    fn press_part(&mut self, part: Option<Part>, cx: f32, button: Button) -> Option<Press> {
        use super::panel::PanelKind as P;
        self.pressed = part.map(|p| (p, Instant::now()));
        self.dirty = true;
        // Pressed without the button held (the dial): a Press all the same.
        if let Some(p) = part {
            if !self.key.is_some_and(|(k, ..)| k == p) {
                self.tap(p);
            }
        }
        if part == Some(Part::Start) {
            self.answer_start();
        }
        let command = |c| Some(Press::Command(c));
        if matches!(part, Some(Part::App(_))) && button != Button::Right {
            self.clicked = part;
        }
        // An app with nothing open, or a new window of one, hops till it shows.
        if let (Some(Part::App(i)), Button::Left | Button::Middle) = (part, button) {
            if let Some(slot) = self.slots.get_mut(i) {
                if button == Button::Middle || slot.item.windows.is_empty() {
                    slot.hop = Some(Instant::now());
                }
            }
        }
        match (part, button) {
            (Some(Part::App(i)), Button::Left) => command(DockCommand::Activate(self.slots.get(i)?.item.key.clone())),
            // As on the taskbar: another window, not closing the ones you have.
            (Some(Part::App(i)), Button::Middle) => command(DockCommand::NewWindow(self.slots.get(i)?.item.key.clone())),
            (Some(Part::App(i)), Button::Right) => Some(Press::Panel(P::App(self.slots.get(i)?.item.key.clone()), cx)),
            // The app chooses whose Start: the dock doesn't know the setting.
            (Some(Part::Start), Button::Left) => command(DockCommand::Start { screen: None, dial: false }),
            // Win+X: the power user menu, as a right click on Start gives.
            (Some(Part::Start), Button::Right) => command(DockCommand::Keys(&[WIN, 0x58])),
            (Some(Part::Arrow), Button::Left) => Some(Press::Panel(P::Tray, cx)),
            (Some(Part::Wifi), Button::Left) => Some(Press::Panel(P::Links, cx)),
            (Some(Part::Sound), Button::Left) => Some(Press::Panel(P::Sound, cx)),
            (Some(Part::Sound), Button::Middle) => command(DockCommand::Mute),
            (Some(Part::Power), Button::Left) => Some(Press::Panel(P::Power, cx)),
            (Some(Part::Clock), Button::Left) => Some(Press::Panel(P::Calendar, cx)),
            // A right click on Wi-Fi, the speaker or the battery: Quick Settings.
            (Some(Part::Wifi | Part::Sound | Part::Power), Button::Right) => Some(Press::Panel(P::Quick, cx)),
            (Some(Part::Desktop), Button::Left) => command(DockCommand::Keys(&[WIN, 0x44])),
            (Some(Part::Wallpaper), Button::Left) => command(DockCommand::Wallpaper("wallpaper:pick".into(), self.along(cx))),
            (Some(Part::Wallpaper), Button::Middle) => command(DockCommand::Wallpaper("wallpaper:shuffle".into(), self.along(cx))),
            (Some(Part::Wallpaper), Button::Right) => Some(Press::Panel(P::Wallpaper, cx)),
            (_, Button::Right) => Some(Press::Panel(P::Bar, cx)),
            _ => None,
        }
    }

    /// The wheel over the speaker changes the volume, as on the taskbar.
    pub fn over_sound(&self, vw: f32) -> bool {
        self.pointer.is_some_and(|(x, _)| self.part_at(vw, x) == Some(Part::Sound))
    }

    /// The wheel over an app, turned by `delta` (120 a notch, 2% each): its
    /// own volume. The name over it stays, saying how loud, in place of its
    /// windows' preview.
    pub fn wheel_app(&mut self, vw: f32, delta: i32) -> Option<DockCommand> {
        if delta == 0 || !self.look.app_volume {
            return None;
        }
        let key = self.pointer.and_then(|(x, _)| self.app_at(vw, x))?;
        if let Some((_, since)) = &mut self.resting {
            *since = Instant::now();
        }
        Some(DockCommand::AppTurn(key, delta as f32 / 120.0 * 0.02))
    }

    /// The wheel over the wallpaper's part, turned by `delta` (120 a notch;
    /// a touchpad's small steps add up): down is the next, up the one
    /// before, one change a notch.
    pub fn wheel_wallpaper(&mut self, vw: f32, delta: i32) -> Vec<DockCommand> {
        let over = self.pointer.is_some_and(|(x, _)| self.part_at(vw, x) == Some(Part::Wallpaper));
        if !over {
            self.wall_wheel = 0;
            return Vec::new();
        }
        self.wall_wheel += delta;
        let notches = self.wall_wheel / 120;
        self.wall_wheel -= notches * 120;
        if notches == 0 {
            return Vec::new();
        }
        let cx = self.at_rest(vw).0.iter().find(|c| c.part == Part::Wallpaper).map_or(vw / 2.0, |c| c.cx);
        self.pressed = Some((Part::Wallpaper, Instant::now()));
        self.dirty = true;
        let action = if notches < 0 { "wallpaper:next" } else { "wallpaper:previous" };
        (0..notches.unsigned_abs().min(8)).map(|_| DockCommand::Wallpaper(action.into(), self.along(cx))).collect()
    }

    /// How far along the screen `cx` (bar DIPs) is, 0 to 1.
    fn along(&self, cx: f32) -> f32 {
        if self.last_vw > 0.0 { (cx / self.last_vw).clamp(0.0, 1.0) } else { 0.5 }
    }

    /// How far along the arrival of `part` is under the pointer, in ms
    /// (real, as the mass moves it runs take it).
    fn hovered_for(&self, part: Part) -> Option<f32> {
        self.resting.filter(|(p, _)| *p == part).map(|(_, at)| at.elapsed().as_secs_f32() * 1000.0) // real time: a mass move
    }

    /// The light of a click on `part`: on at once and decaying as light does,
    /// gone by 120 ms.
    fn press_of(&self, part: Part) -> f32 {
        match self.pressed {
            Some((p, at)) if p == part => mass::light(press_ms(at)),
            _ => 0.0,
        }
    }

    /// Where the window should take the pointer, in window DIPs: the bar, and
    /// while it's in use the space above it.
    pub fn area(&self, form: Form, vw: f32, vh: f32) -> D2D_RECT_F {
        let (_, _, total) = self.at_rest(vw);
        let r = self.body(vw, vh, form, total);
        if !self.on {
            return rect(0.0, 0.0, 0.0, 0.0);
        }
        if self.reveal.target < 0.5 {
            // Hidden over a maximized window: a strip at the very bottom brings
            // it back. Over full screen or a game, nothing does while it goes.
            if self.gone_for_good() {
                return rect(0.0, 0.0, 0.0, 0.0);
            }
            return rect(r.left, vh - 3.0, r.right - r.left, 3.0);
        }
        // Fixed while it's in use: the top of the bar at rest, and room for labels.
        let (grow, head) = if self.hovering() { (72.0, HEAD + self.look.rise()) } else { (12.0, 8.0) };
        let top = vh - self.look.bar - 8.0;
        D2D_RECT_F { left: r.left - grow, top: top - head, right: r.right + grow, bottom: vh }
    }

    /// Where the Start button is drawn while its gear is all that moves, and
    /// nothing but the gear's cell needs drawing again: at rest, nothing
    /// under the pointer or the dial, the same minute on the clock.
    fn gear_alone(&self, g: &Gfx) -> Option<D2D_RECT_F> {
        if !self.still || self.away() || self.resting.is_some() || self.dialled() || self.label.value > 0.0 || self.mark_a.value > 0.0 || self.clock.2 != self.minute {
            return None;
        }
        let (vw, vh) = size(g);
        if (self.last_vw, self.last_scale) != (vw, g.scale) {
            return None;
        }
        let form = g.theme.island_form;
        let (cells, _, total) = self.layout(vw);
        let cell = cells.iter().find(|c| c.part == Part::Start)?;
        let r = self.body(vw, vh, form, total);
        let (cx, side, iy) = self.place_of(cell, 0.0, well_of(form, r), r.bottom, 0.0, g.scale);
        Some(super::drive::reach(cx, iy, side))
    }

    /// Where a cell's icon is drawn (its middle) and how big, on whole device
    /// pixels: the swell, a move along the bar and the lift never land between
    /// them. Swelling lifts it out of the bar, upward only.
    fn place_of(&self, cell: &Cell, shift: f32, well: D2D_RECT_F, bottom: f32, up: f32, scale: f32) -> (f32, f32, f32) {
        let side = on_pixels((self.look.icon * cell.swell).min(cell.fit.max(12.0)), scale);
        (on_pixels(cell.cx + shift, scale), side, self.look.stands((well.top + well.bottom) / 2.0, bottom, cell.swell, side, up, scale))
    }

    pub fn draw(&mut self, g: &Gfx, pictures: &mut Pictures) {
        self.read_clock();
        // A tooth of the gear's draws its own cell again, the rest of the bar
        // left as it was last drawn.
        let alone = self.gear_alone(g).is_some_and(|r| g.begin_in(r));
        if !alone {
            g.begin();
        }
        self.finished_frame();
        if let Some(glass) = &g.glass {
            glass.clear();
        }
        if self.slots.is_empty() && !self.on {
            return;
        }
        let tk = g.theme.clone();
        let (vw, vh) = size(g);
        self.last_vw = vw;
        self.last_scale = g.scale;
        self.follow_drag(vw);
        let (time, date, minute) = self.clock.clone();
        let shape_form = tk.island_form;
        let (cells, _, total) = self.layout(vw);
        let r = self.body(vw, vh, shape_form, total);
        let flip = r.top + r.bottom;
        g.transform(Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: -1.0, M31: 0.0, M32: flip });
        form::body_flipped(g, shape_form, r, flip, 1.0);
        g.transform(Matrix3x2::identity());

        let well = well_of(shape_form, r);
        let cy = (well.top + well.bottom) / 2.0;
        let dialled = self.dial_part(vw);
        let hovered = dialled.or(self.resting.map(|(p, _)| p));
        let calm = motion::calm();

        for cell in cells.iter().filter(|c| !alone || c.part == Part::Start) {
            // An app moving along the bar is drawn where it has got to.
            let shift = match cell.part {
                Part::App(i) => self.slots.get(i).map_or(0.0, |s| s.shift.value),
                _ => 0.0,
            };
            // Resting on it a while, it breathes, when that's on.
            let breathes = !calm && hovered == Some(cell.part) && matches!(cell.part, Part::Start | Part::App(_));
            let (cx, side, iy) = self.place_of(cell, shift, well, r.bottom, if breathes { self.breath_now() } else { 0.0 }, g.scale);
            // Pressed (a Press): sunk 2 DIPs on whole pixels and 12% darker;
            // let go, back up as a Detent.
            let pressed = self.pressed_in(cell.part, Instant::now());
            let iy = if calm { iy } else { iy + on_pixels(mass::PRESS_SINK * pressed, g.scale) };
            // The plate lights with a click, the light decaying.
            let press = self.press_of(cell.part);
            // At home from the start: no scan, no brackets snapping in, no spin.
            let hover = self.hovered_for(cell.part).filter(|_| !calm);
            let light = self.light_of(cell.part);
            if light > 0.01 {
                if matches!(cell.part, Part::Start | Part::App(_)) {
                    piston(g, shape_form, cx, iy, side, well, hover.unwrap_or(1000.0), light, press);
                } else if !matches!(cell.part, Part::Desktop) {
                    lamp(g, shape_form, cell.cx, cell.w, well, light);
                }
            }
            let light = self.light_of(cell.part);
            // An app's hop: a gravity bounce, the icon a pixel shorter as it
            // lands, standing on its foot.
            let hop = match cell.part {
                Part::App(i) if self.look.hop > 0.0 => self.slots.get(i).and_then(Slot::hopping).map(|ms| Hop::now().at(ms)).map(|(high, landing)| (high * self.look.hop / HOP, landing)),
                _ => None,
            };
            let squash = if hop.is_some_and(|(_, landing)| landing) { (side - 1.0 / g.scale) / side } else { 1.0 };
            // The plate behind it darkens as it's pressed in.
            if pressed > 0.0 && matches!(cell.part, Part::App(_)) {
                let half = (cell.w - 8.0).max(0.0) / 2.0;
                if let Some(plate) = g.polygon(&cut_box(rect(cx - half, well.top + 3.0, half * 2.0, well.bottom - well.top - 6.0))) {
                    g.fill(&plate, BLACK, mass::PRESS_DARKEN * pressed.clamp(0.0, 1.0));
                }
            }
            match cell.part {
                Part::Start => {
                    let now = Instant::now();
                    let d = self.drive.frame(now);
                    super::drive::draw(g, cx, iy, side, d);
                    super::drive::darken(g, cx, iy, side, mass::PRESS_DARKEN * pressed.clamp(0.0, 1.0));
                    self.drive.drew(d, now);
                    if !self.start_press_moving(now) {
                        self.start_press = None;
                    }
                }
                Part::App(i) => {
                    let Some(slot) = self.slots.get(i) else {
                        g.transform(Matrix3x2::identity());
                        continue;
                    };
                    let a = clamp01(slot.presence.value);
                    let item = &slot.item;
                    let half = (cell.w - 8.0).max(0.0) / 2.0;
                    let pad = rect(cx - half, well.top + 3.0, half * 2.0, well.bottom - well.top - 6.0);
                    // Asking for attention takes over from being in front, and
                    // hands back to it, by fading.
                    let flash = clamp01(slot.flash.value);
                    let on = a * clamp01(slot.lit.value) * (1.0 - flash);
                    if on > 0.01 {
                        if let Some(plate) = g.polygon(&cut_box(pad)) {
                            g.fill(&plate, tk.hot_shade, on);
                            g.stroke(&plate, tk.hot_line, 0.7 * on, 1.0);
                        }
                    }
                    if flash > 0.01 {
                        // A few flashes, then it holds, as the taskbar does:
                        // each lit at once and decaying as light does.
                        let beat = match slot.flash_since {
                            Some(at) if slot.pulsing() && !calm => mass::light(press_ms(at) % motion::feel().real(FLASH_MS)),
                            _ => 0.7,
                        };
                        if let Some(plate) = g.polygon(&cut_box(pad)) {
                            g.fill(&plate, tk.accent, (0.2 + 0.55 * beat) * a * flash);
                        }
                    }
                    // Opening, it hops: on whole pixels. Landing, the icon
                    // alone is a device pixel shorter, standing on its foot.
                    let iy = iy - hop.map_or(0.0, |(high, _)| on_pixels(high, g.scale));
                    if squash < 1.0 {
                        let foot = iy + side / 2.0;
                        g.transform(Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: squash, M31: 0.0, M32: foot * (1.0 - squash) });
                    }
                    let place = rect(cx - side / 2.0, iy - side / 2.0, side, side);
                    match pictures(g, &item.icon) {
                        Some((bitmap, w, h, fade)) => {
                            // The stand-in it takes over from goes as it comes.
                            if fade < 1.0 {
                                g.icon("apps", cx, iy, 17.0, tk.soft, a * (1.0 - fade));
                            }
                            fitted_small(g, &bitmap, w, h, place, a * fade);
                        }
                        None => g.icon("apps", cx, iy, 17.0, tk.soft, a),
                    }
                    // Open only on other desktops: two small squares in its corner,
                    // one behind the other, as desktops stack in Task View.
                    if item.elsewhere {
                        let (mx, my) = (place.right - 3.0, place.top - 1.0);
                        g.fill_round(rect(mx - 2.0, my - 2.0, 6.0, 6.0), 0.0, tk.soft, a * 0.6);
                        g.fill_round(rect(mx, my, 6.0, 6.0), 0.0, tk.ink, a);
                    }
                    // Something of its own going on: a bar under it for how far.
                    let heard = self.heard.as_ref().filter(|(key, ..)| *key == item.key).map_or(0.0, |_| clamp01(self.heard_a.value));
                    if heard > 0.01 {
                        // Its own volume, as it's turned.
                        let bar = rect(cx - half + 4.0, well.bottom - 6.0, (half - 4.0) * 2.0, 3.0);
                        g.fill_round(bar, 0.0, tk.line_strong, a * heard);
                        g.fill_round(rect(bar.left, bar.top, (bar.right - bar.left) * clamp01(self.heard_level.value), 3.0), 0.0, tk.accent, a * heard);
                    }
                    let a = a * (1.0 - heard);
                    if let Some(p) = item.progress {
                        let bar = rect(cx - half + 4.0, well.bottom - 6.0, (half - 4.0) * 2.0, 3.0);
                        g.fill_round(bar, 0.0, tk.line_strong, a);
                        g.fill_round(rect(bar.left, bar.top, (bar.right - bar.left) * clamp01(p), 3.0), 0.0, tk.accent, a);
                    }
                    // Its running mark: short while it's open, long and lit while
                    // it's in front, growing between the two.
                    let run = clamp01(slot.running.value);
                    if run > 0.01 && item.progress.is_none() {
                        let front = clamp01(slot.lit.value);
                        let mw = (7.0 + 11.0 * front) * run;
                        g.fill_round(rect(cx - mw / 2.0, well.bottom - 5.0, mw, 2.5), 0.0, mix(tk.dock_indicator, tk.dock_indicator_front, front), a * run);
                    }
                }
                Part::Arrow => {
                    // It turns down while the hidden icons are open.
                    let tip = 3.0 * (1.0 - 2.0 * clamp01(self.arrow.value));
                    let ink = mix(tk.soft, tk.ink, light);
                    g.line((cx - 5.0, cy + tip), (cx, cy - tip), ink, 1.0, 1.7);
                    g.line((cx, cy - tip), (cx + 5.0, cy + tip), ink, 1.0, 1.7);
                }
                Part::Wifi => {
                    if has_network_spot(&self.status) {
                        g.icon(network_icon(&self.status), cx, iy, 16.0, tk.ink, 1.0);
                    }
                }
                Part::Sound => g.icon(volume_icon(&self.status), cx, iy, 16.0, tk.ink, 1.0),
                Part::Power => match self.status.battery {
                    Some((percent, charging)) => {
                        let glyph = battery_icon(percent, charging).to_string();
                        g.center(&glyph, &g.fonts.icon, rect(cx - 16.0, iy - 16.0, 32.0, 32.0), if percent <= 15 && !charging { tk.signal } else { tk.ink }, 1.0);
                    }
                    None => g.icon("power", cx, iy, 16.0, tk.ink, 1.0),
                },
                Part::Clock => {
                    self.minute = minute;
                    g.center(&time, &g.fonts.mono, rect(cx - CLOCK / 2.0, cy - 19.0, CLOCK, 20.0), tk.ink, 1.0);
                    g.center(&date, &g.fonts.tag, rect(cx - CLOCK / 2.0, cy + 2.0, CLOCK, 15.0), tk.soft, 1.0);
                }
                Part::Desktop => {
                    g.line((cx, well.top + 8.0), (cx, well.bottom - 8.0), mix(tk.line_strong, tk.ink, light), 1.0, 1.0 + 2.0 * light);
                }
                Part::Wallpaper => {
                    // A small picture of the wallpaper, filling its frame, with
                    // a hairline edge; the glyph until it's loaded.
                    let frame = rect(cx - THUMB.0 / 2.0, iy - THUMB.1 / 2.0, THUMB.0, THUMB.1);
                    let thumb = &self.status.wall.thumb;
                    match (!thumb.is_empty()).then(|| pictures(g, thumb)).flatten() {
                        Some((bitmap, w, h, fade)) => {
                            if fade < 1.0 {
                                g.icon("wallpaper", cx, iy, 16.0, tk.ink, 1.0 - fade);
                            }
                            filled(g, &bitmap, w, h, frame, fade);
                            g.stroke_round(frame, 0.0, mix(tk.line_strong, tk.ink, light), 1.0, 1.0);
                        }
                        None => g.icon("wallpaper", cx, iy, 16.0, tk.ink, 1.0),
                    }
                }
            }
            if squash < 1.0 {
                g.transform(Matrix3x2::identity());
            }
        }
        // The rules between the groups.
        if let Some(apps) = cells.iter().find(|c| matches!(c.part, Part::App(_))) {
            let x = apps.cx - apps.w / 2.0;
            g.line((x, well.top + 10.0), (x, well.bottom - 10.0), tk.line_strong, 1.0, 1.0);
        }
        if let Some(arrow) = cells.iter().find(|c| c.part == Part::Arrow) {
            let x = arrow.cx - arrow.w / 2.0;
            g.line((x, well.top + 8.0), (x, well.bottom - 8.0), tk.line_strong, 1.0, 1.0);
        }

        // The dial's highlight glides to what it's on.
        match dialled.and_then(|p| cells.iter().find(|c| c.part == p)) {
            Some(cell) => {
                let w = cell.w.max(16.0) - 4.0;
                if self.mark_a.value < 0.05 {
                    self.mark_x.snap(cell.cx);
                    self.mark_w.snap(w);
                }
                self.mark_x.to(cell.cx);
                self.mark_w.to(w);
                self.mark_a.to(1.0);
            }
            None => self.mark_a.to(0.0),
        }
        let marked = clamp01(self.mark_a.value);
        if marked > 0.01 {
            let (x, w) = (self.mark_x.value, self.mark_w.value);
            dial_mark(g, rect(x - w / 2.0, well.top + 3.0, w, well.bottom - well.top - 6.0), false, marked);
        }

        // The name of what's under the pointer, on a small plate that follows it.
        if let Some(cell) = hovered.and_then(|p| cells.iter().find(|c| c.part == p)) {
            let name = match cell.part {
                Part::Start => "Start".to_string(),
                Part::App(i) => self.slots.get(i).map_or(String::new(), |s| match self.heard.as_ref().filter(|(key, ..)| *key == s.item.key) {
                    Some((_, level, _)) => format!("{} · {}", s.item.name, heard_words(*level)),
                    None => s.item.name.clone(),
                }),
                Part::Arrow => "Hidden icons".to_string(),
                Part::Wifi => match (&self.status.network, self.status.wired, self.status.wifi_on) {
                    (Some((n, _)), ..) => n.clone(),
                    (None, true, _) => "Ethernet".to_string(),
                    (None, false, None) => "Bluetooth".to_string(),
                    _ => "Wi-Fi and Bluetooth".to_string(),
                },
                Part::Sound => self.status.outputs.iter().find(|o| o.2).map_or("Sound".to_string(), |o| o.1.clone()),
                Part::Power => self.status.battery.map_or("Power".to_string(), |(p, _)| format!("{p}%")),
                Part::Clock => "Calendar and notifications".to_string(),
                Part::Desktop => "Show desktop".to_string(),
                Part::Wallpaper if self.status.wall.name.is_empty() => "Wallpaper".to_string(),
                Part::Wallpaper => self.status.wall.name.clone(),
            };
            // Measured once for each name, not every frame.
            if self.measured.0 != name {
                self.measured = (name.clone(), (g.width_of(&name, &g.fonts.small) + 26.0).max(64.0));
            }
            let w = self.measured.1;
            let x = within(cell.cx - w / 2.0, 4.0, vw - w - 4.0);
            if self.label.value < 0.05 {
                self.label_x.snap(x);
                self.label_w.snap(w);
            }
            self.label_x.to(x);
            self.label_w.to(w);
            self.label_text = name;
        }
        let a = clamp01(self.label.value);
        if a > 0.01 {
            let (w, x) = (self.label_w.value, self.label_x.value);
            let tab = rect(x, r.top - 40.0 - self.look.rise() + (1.0 - a) * 6.0, w, 26.0);
            if let Some(plate) = g.polygon(&cut_box(tab)) {
                g.fill(&plate, tk.screen, 0.95 * a);
                g.stroke(&plate, tk.line_strong, a, 1.0);
            }
            g.fill_round(rect(tab.left + 7.0, tab.top + 9.0, 3.0, 8.0), 0.0, tk.signal, a);
            g.center(&self.label_text, &g.fonts.small, rect(tab.left + 8.0, tab.top, w - 12.0, 26.0), tk.ink, a);
        }
    }
}

/// How long what comes onto an icon under the pointer moves (real ms): its
/// scan (Light) and its brackets (a Detent).
fn hover_ms() -> f32 {
    Move::new(Class::Light).ms.max(Move::new(Class::Detent).ms)
}

/// Two items show the same on the bar. A window's title doesn't show there.
fn looks_the_same(a: &DockItem, b: &DockItem) -> bool {
    (&a.name, &a.icon, a.windows.len(), a.active, a.pinned, a.flashing, a.progress.map(|p| (p * 100.0) as i32), a.elsewhere)
        == (&b.name, &b.icon, b.windows.len(), b.active, b.pinned, b.flashing, b.progress.map(|p| (p * 100.0) as i32), b.elsewhere)
}

/// The well of a bar standing at `r`: a [`form`]'s, turned over.
fn well_of(form: Form, r: D2D_RECT_F) -> D2D_RECT_F {
    let (w, flip) = (form::well_rect(form, r), r.top + r.bottom);
    D2D_RECT_F { left: w.left, top: flip - w.bottom, right: w.right, bottom: flip - w.top }
}

struct Cell {
    part: Part,
    cx: f32,
    w: f32,
    swell: f32,
    /// How wide its icon may be drawn: its width had the neighbours made
    /// room for all of its swell (with less spacing it reaches over them).
    fit: f32,
}

/// An icon riding up out of the bar: a plate on two piston rods, a hard shadow,
/// brackets that snap in round it, and one scan down its face. It sinks back the
/// way it came. The Shutter's plate leans like its meters.
#[allow(clippy::too_many_arguments)]
fn piston(g: &Gfx, form: Form, cx: f32, iy: f32, side: f32, well: D2D_RECT_F, ms: f32, arrive: f32, press: f32) {
    let tk = &*g.theme;
    let half = side / 2.0 + PLATE;
    // With reduced motion it comes up where it stands, and a press only lights it.
    let calm = motion::calm();
    let sunk = if calm { 0.0 } else { (1.0 - arrive) * 12.0 + press * 5.0 };
    let top = iy - side / 2.0 - PLATE + sunk;
    let bottom = iy + side / 2.0 + PLATE + sunk;
    let lean = if form == Form::Shutter { 7.0 } else { 0.0 };
    let pts = [(cx - half + lean, top), (cx + half + lean - 7.0, top), (cx + half + lean, top + 7.0), (cx + half - lean, bottom), (cx - half - lean + 7.0, bottom), (cx - half - lean, bottom - 7.0)];
    // The rods, down into the bar. A console's blocks just rise.
    let flat = form == Form::Elbow;
    if !flat {
        for x in [cx - half * 0.55, cx + half * 0.55] {
            g.line((x, bottom), (x, well.bottom), tk.bolt, arrive, 3.0);
            g.line((x - 1.0, bottom), (x - 1.0, well.bottom), tk.plate_ink, 0.3 * arrive, 1.0);
        }
    }
    let shadow: Vec<(f32, f32)> = pts.iter().map(|p| (p.0 + 4.0, p.1 + 5.0)).collect();
    if let Some(s) = g.polygon(&shadow) {
        g.fill(&s, BLACK, 0.4 * arrive);
    }
    let Some(plate) = g.polygon(&pts) else { return };
    g.fill(&plate, tk.plate_shade, arrive);
    if let Some(lit) = g.polygon(&super::kit::lit_part(&pts)) {
        g.fill(&lit, tk.plate_lit, tk.plate_lit_mix * arrive);
    }
    // One scan, top to bottom, on the way in: a Light move.
    let scan = Move::new(Class::Light);
    if ms < scan.ms {
        let p = scan.at(ms);
        let y = top + (bottom - top) * p;
        g.push_shape(&plate);
        g.fill_round(rect(cx - half - 12.0, y - 3.0, half * 2.0 + 24.0, 6.0), 0.0, tk.signal, 0.55 * (1.0 - p));
        g.pop_shape();
    }
    g.stroke(&plate, if press > 0.01 { tk.signal } else { tk.outline }, arrive, tk.outline_width);
    g.line(pts[0], pts[1], tk.plate_ink, 0.35 * arrive, 1.0);
    if flat {
        return;
    }
    // Brackets: on at once, 10 DIPs out, closing in as a Detent.
    let out = 10.0 * (1.0 - Move::new(Class::Detent).at(ms));
    brackets(g, rect(cx - half, top, half * 2.0, bottom - top), 3.0 + out, 7.0, tk.accent, arrive, 1.6);
    // A press sends a ring out from the plate.
    if press > 0.01 && !calm {
        let ring = (1.0 - press) * 16.0;
        if let Some(r) = g.polygon(&cut_box(rect(cx - half - ring, top - ring, (half + ring) * 2.0, bottom - top + ring * 2.0))) {
            g.stroke(&r, tk.signal, press * 0.8, 1.4);
        }
    }
}

/// A lamp coming on behind a system icon, with a tick along the bar's edge.
fn lamp(g: &Gfx, form: Form, cx: f32, w: f32, well: D2D_RECT_F, a: f32) {
    let tk = &*g.theme;
    let r = rect(cx - w / 2.0 + 2.0, well.top + 5.0, w - 4.0, well.bottom - well.top - 10.0);
    if let Some(plate) = g.polygon(&cut_box(r)) {
        g.fill(&plate, tk.plate_lit, tk.plate_lit_mix * a);
        g.stroke(&plate, tk.line_strong, a, 1.0);
    }
    let width = (w - 12.0) * a;
    let lean = if form == Form::Shutter { 3.0 } else { 0.0 };
    g.fill_quads(&[[(cx - width / 2.0 + lean, well.bottom - 5.0), (cx + width / 2.0 + lean, well.bottom - 5.0), (cx + width / 2.0, well.bottom - 2.5), (cx - width / 2.0, well.bottom - 2.5)]], tk.signal, a);
}

/// A box with two corners cut, as on the wheel's plates.
pub(super) fn cut_box(r: D2D_RECT_F) -> Vec<(f32, f32)> {
    cut_corners(r, 6.0, 0.3)
}

#[cfg(test)]
#[path = "dock_tests.rs"]
mod tests;
