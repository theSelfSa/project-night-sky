//! The UI thread: a hidden window, its message loop, the engine and every
//! action. Dial messages, focus changes, timers and the tray all arrive here
//! as window messages, so the engine never needs locks.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use nightsky_engine::{Config, Engine, Focus, Hand};
use nightsky_protocol::Message;
use nightsky_win::keyboard::Raw;
use nightsky_win::media::Media;
use nightsky_win::{audio::Audio, focus, power};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::ExitProcess;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EVENT_SYSTEM_FOREGROUND,
    DestroyWindow, GetForegroundWindow, GetMessageW, KillTimer, MSG, PBT_APMSUSPEND, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SetTimer, TranslateMessage, WINDOW_EX_STYLE, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_ENDSESSION, WM_LBUTTONUP, WM_POWERBROADCAST,
    SPI_SETCLIENTAREAANIMATION, SPI_SETDESKWALLPAPER, WM_DISPLAYCHANGE, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMECHANGE, WM_TIMER, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{Result, w};

use nightsky_ipc::{Server, json};

use crate::integrations::Integrations;
use crate::mods::{Event as ModEvent, FocusEvent, Mods};
use crate::script::{self, Scripts};
use crate::fullscreen;
use crate::island::{Island, Nav, Options, Show};
use crate::media_worker::MediaWorker;
use crate::pointers::Pointers;
use crate::tray::{self, Tray};
use crate::{device, log, paths, watch};

mod actions;
mod autostart;
mod channel;
mod dial_nav;
mod aim;
pub mod awake;
mod codes;
mod copies;
pub(crate) mod board;
mod audio_devices;
mod mouse;
mod shortcuts;
mod activities;
mod calendar;
mod clips;
mod clocks;
mod sources;
mod desktops;
mod dock_host;
mod island_windhawk;
mod downloads;
mod effects;
mod everyday;
mod files;
mod lifecycle;
mod look;
mod looks;
mod drop_ring;
#[cfg(test)]
mod ring_live;
mod menus;
mod context;
mod modding;
mod overview;
mod password;
mod players;
mod quick;
mod signals;
mod sound;
mod start;
mod start_files;
mod start_sources;
mod switcher;
mod vibe;
mod wall_sources;
mod windhawk_hold;
mod window_tools;
mod wallpick;
mod work;

use actions::ActionState;
use channel::{control_name, enqueue, enqueue_dock, enqueue_start};
use dial_nav::{DialNav, PressTurn, Route, reaches_settings, stays_with_settings};
use dock_host::DockHost;
use lifecycle::DialState;
use password::PasswordWatch;
use signals::{BatteryState, Signals, start_signals};
use sound::Sound;
use switcher::SwitcherState;
use work::Work;

pub const WM_APP_DIAL: u32 = WM_APP + 1;
pub const WM_APP_TRAY: u32 = WM_APP + 2;
pub const WM_APP_RELOAD: u32 = WM_APP + 3;
pub const WM_APP_STATUS: u32 = WM_APP + 4;
pub const WM_APP_IPC: u32 = WM_APP + 5;
/// Another output became the default: watch its volume instead.
const WM_APP_OUTPUT: u32 = WM_APP + 6;
/// A sound output came or went.
const WM_APP_OUTPUTS: u32 = WM_APP + 24;
/// A Bluetooth device connected or dropped.
pub const WM_APP_LINK: u32 = WM_APP + 25;
/// A key for the switcher, from the Alt+Tab listener.
const WM_APP_SWITCH: u32 = nightsky_win::alt_tab::SWITCH_MESSAGE;
/// The Win key pressed alone, with the switch for it on.
const WM_APP_WIN_KEY: u32 = nightsky_win::alt_tab::START_MESSAGE;
/// A real Win key reached the hook late.
const WM_APP_WIN_LATE: u32 = nightsky_win::alt_tab::LATE_MESSAGE;
/// Windows' own Start came to the front.
const WM_APP_WINDOWS_START: u32 = WM_APP + 31;
/// Win+N, taken from explorer: the clock's panel.
const WM_APP_PANEL: u32 = nightsky_win::shell_start::PANEL_MESSAGE;
/// The tray's icons changed.
const WM_APP_ICONS: u32 = WM_APP + 8;
/// Wi-Fi, Bluetooth or the battery changed.
const WM_APP_SYSTEM: u32 = WM_APP + 9;
/// Windows' pointer settings were written.
const WM_APP_POINTERS: u32 = WM_APP + 10;
/// The computer is awake, though Windows never said so.
pub const WM_APP_AWAKE: u32 = WM_APP + 11;
/// The actions worker finished something.
const WM_APP_WORK: u32 = WM_APP + 12;
/// An answer about the keyboard focus: `wparam` is the question, `lparam` the answer.
const WM_APP_PASSWORD: u32 = WM_APP + 13;
/// Windows says a window took a screen, or gave it back.
const WM_APP_FULL_SCREEN: u32 = WM_APP + 14;
/// The Start menu has been read for the dock.
const WM_APP_CATALOG: u32 = WM_APP + 15;
/// The virtual desktops changed.
const WM_APP_DESKTOPS: u32 = WM_APP + 17;
/// An app started or stopped using the microphone or camera.
const WM_APP_CALLS: u32 = WM_APP + 26;
/// A call started or stopped ringing (an incoming call's notification).
const WM_APP_RINGS: u32 = WM_APP + 28;
/// OBS started or stopped recording or streaming.
const WM_APP_OBS: u32 = WM_APP + 27;
/// What's looked for on its own thread was found, or still is (looks.rs).
const WM_APP_LOOKS: u32 = WM_APP + 36;
/// The calendar's meetings were read.
const WM_APP_MEETINGS: u32 = WM_APP + 37;
/// A Windhawk mod was switched on or off (`windhawk_hold`).
const WM_APP_WINDHAWK: u32 = WM_APP + 34;
/// Wallpaper Engine's `config.json` was written (`everyday`).
const WM_APP_ENGINE_CONFIG: u32 = WM_APP + 35;
/// Quick Look's keys in Explorer (`look`).
const WM_APP_LOOK: u32 = WM_APP + 45;
/// The program the PC was kept awake for has ended.
const WM_APP_LET_SLEEP: u32 = WM_APP + 46;
/// A sign-in code came with a notification.
const WM_APP_CODE: u32 = WM_APP + 47;
/// The pointer rested in the hot corner.
const WM_APP_CORNER: u32 = WM_APP + 52;
/// A window's own menu, asked for on the dock: (window, point on screen).
pub(super) const WM_APP_WINDOW_MENU: u32 = WM_APP + 16;

const TIMER_GESTURE: usize = 1;
const TIMER_FOCUS: usize = 2;
const TIMER_RELOAD: usize = 3;
/// A mod's files changed: the mods are read again, once they settle.
const TIMER_MODS: usize = 34;
const TIMER_NOW_PLAYING: usize = 4;
const TIMER_FOCUS_DONE: usize = 5;
const TIMER_TOUR: usize = 6;
const TIMER_TRY: usize = 8;
const TIMER_REPAINT: usize = 9;
const TIMER_SWITCH: usize = 10;
/// The front app's windows are counted again, for its own key.
const TIMER_SAME_APP: usize = 64;
/// All windows at once: something changed, and its window lost the keyboard.
const TIMER_OVERVIEW: usize = 66;
const TIMER_OVERVIEW_LOST: usize = 67;
const TIMER_DOCK: usize = 11;
const TIMER_POINTERS: usize = 12;
const TIMER_LATER: usize = 13;
const TIMER_PUMP: usize = 14;
const TIMER_PASSWORD_ASK: usize = 15;
const TIMER_PASSWORD_LATE: usize = 16;
const TIMER_DISPLAYS: usize = 17;
const TIMER_POINTERS_AGAIN: usize = 18;
const TIMER_TITLE: usize = 19;
const TIMER_BRIGHTNESS: usize = 20;
const TIMER_NAV: usize = 21;
const TIMER_AIM: usize = 22;
const TIMER_HOLD: usize = 23;
const TIMER_AUDIO: usize = 24;
const TIMER_OUTPUTS: usize = 25;
const TIMER_STRANDED: usize = 26;
const TIMER_PLAYER: usize = 27;
/// Once a second while there are live activities.
const TIMER_ACTIVITIES: usize = 28;
/// Every couple of seconds, for what live activities are read by looking.
const TIMER_SOURCES: usize = 29;
/// The quick timer's time is up.
const TIMER_COUNTDOWN: usize = 30;
/// Once a second while Start is open, for its side data.
const TIMER_START: usize = 31;
/// Looks again whether Windows' own Start shows, 150 and 500 ms after the Win
/// key opened or closed Project Night Sky's.
const TIMER_WIN_GUARD: usize = 32;
const TIMER_WIN_GUARD_LATE: usize = 33;
/// A look being tried goes back.
const TIMER_LOOK: usize = 40;
/// The next turn between light and dark.
const TIMER_LIGHT_DARK: usize = 41;
/// Now and then, so file search keeps up with the drives.
const TIMER_FILES: usize = 45;
/// A menu the island hasn't shown yet.
const TIMER_MENU: usize = 60;
/// The menu helper hasn't answered yet.
const TIMER_CONTEXT: usize = 61;
/// Explorer's menu for files let go of.
const TIMER_DROP: usize = 65;
/// Keep awake has reached its time.
const TIMER_AWAKE: usize = 62;
/// A copied sign-in code leaves the clipboard.
const TIMER_CODE: usize = 63;
/// Lets Alt-Tab settle before switching profiles.
const FOCUS_SETTLE_MS: u32 = 75;
/// How soon after a title changes it's looked at. Each change doesn't put this
/// off, unlike the front window settling: a title can change all day.
const TITLE_SETTLE_MS: u32 = 150;
/// Editors save in several writes; reload once they are done.
const RELOAD_SETTLE_MS: u32 = 200;
const POINTERS_SETTLE_MS: u32 = 500;
/// Windows can load its own pointers later still, after an unlock or a new screen.
const POINTERS_AGAIN_MS: u32 = 3000;
/// Plugging in a screen sends a burst of changes.
const DISPLAYS_SETTLE_MS: u32 = 150;
/// How soon to try again what came in while an action held the app.
const LATER_MS: u32 = 15;
/// Stopping normally takes a moment. Past this something is stuck, most likely
/// a write to the dial, and the old process mustn't sit on the instance mutex:
/// every later start would see it and quietly end.
/// Closed to have Windows' own back ([`crate::landing::FOR_GOOD`]).
static FOR_GOOD: AtomicBool = AtomicBool::new(false);
const STOP_LIMIT: Duration = Duration::from_secs(3);

static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// The dial, for power messages that arrive while the app is busy (sleep from
/// the dial: Windows asks during the sleep call itself).
static DEVICE: std::sync::OnceLock<Arc<device::Shared>> = std::sync::OnceLock::new();

/// The settings app: while it is in focus the dial selects controls instead of acting.
const SETTINGS_EXE: &str = "nightsky-settings.exe";

const WM_CLIPBOARDUPDATE: u32 = 0x031D;
const WM_DPICHANGED: u32 = 0x02E0;
const WM_INPUT: u32 = 0x00FF;
/// Consumer usage the dial's knob click sends while it is handed back.
const MUTE: u16 = 0xE2;
const VOLUME_UP: u16 = 0xE9;
const VOLUME_DOWN: u16 = 0xEA;

const PBT_POWERSETTINGCHANGE: u32 = 0x8013;
const PBT_APMPOWERSTATUSCHANGE: u32 = 0x000A;
const PBT_APMRESUMESUSPEND: u32 = 0x0007;
const PBT_APMRESUMEAUTOMATIC: u32 = 0x0012;
const HSHELL_WINDOWCREATED: usize = 1;
const HSHELL_WINDOWDESTROYED: usize = 2;
const HSHELL_WINDOWACTIVATED: usize = 4;
/// A window's title in the taskbar was drawn again. Only windows with a button
/// there are heard, which is every window a title means anything for: browsers
/// and players. A tool window's title can lag, but a dial event looks at the window
/// in front again if it's been over 1.5 s (`on_input`), so nothing acts on an old one.
const HSHELL_REDRAW: usize = 6;
const HSHELL_WINDOWREPLACED: usize = 13;
const HSHELL_MONITORCHANGED: usize = 16;
/// The window activated covers its whole screen.
const HSHELL_RUDEAPPACTIVATED: usize = 0x8004;
const HSHELL_FLASH: usize = 0x8006;
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_CONSOLE_CONNECT: usize = 1;
const WTS_REMOTE_CONNECT: usize = 3;
const WTS_SESSION_LOGON: usize = 5;
const WTS_SESSION_LOCK: usize = 7;
const WTS_SESSION_UNLOCK: usize = 8;
/// The session is locked: the dial does sound and nothing else.
static LOCKED: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static SHELL_HOOK: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static LATER: RefCell<Vec<Later>> = const { RefCell::new(Vec::new()) };
}

/// What came in while an action held the app, to do once it's free.
#[derive(Clone, Copy, PartialEq)]
enum Later {
    Wake,
    Dial,
    Status,
    Output,
    Links,
    Ipc,
    Icons,
    System,
    Clipboard,
    DialMute,
    TaskbarCreated,
    /// Windows' taskbar may be back or its auto-hide changed.
    TaskbarState,
    /// A screen reader started or ended.
    ScreenReader,
    /// The Start menu has been read.
    Catalog,
    /// Windows said the session was ending, then went on.
    SessionGoesOn,
    Work,
    /// Overlays down: the session locked, or the computer is going to sleep.
    Quiet,
    FullScreen,
    Unlocked,
    Password(usize, bool),
    /// A key for the switcher.
    Switch(usize),
    /// Win and a number, for the dock.
    DockNumber(usize),
    /// The Win key alone: `FROM_HELPER` when `nightsky-keys` heard it, and
    /// the hook's time for Win coming up.
    WinKey(usize, u32),
    /// Windows' own Start came to the front.
    WindowsStart,
    /// Win+N: the clock's panel opens or closes.
    WinN,
    /// Win+A, at the key's time: Quick Settings opens or closes.
    WinA(u32),
    /// Win+W held: what (`shell_start`'s `WALL_` words), at the key's time.
    WinW(usize, u32),
    WinV,
    Battery(power::Battery),
    /// A mouse event on the tray icon.
    Tray(u32),
    /// What was chosen on the tray icon's menu.
    Command(Option<tray::Command>),
    /// News from the shell hook: (what, which window).
    Shell(usize, isize),
    /// A window's own menu: (window, point on screen).
    WindowMenu(isize, i32, i32),
    /// The same two as Windows draws them, when Project Night Sky's own couldn't be shown.
    WindowNative(isize, i32, i32),
    TrayNative,
    /// The right button, held over files or the desktop.
    Hold(nightsky_win::hold::Event),
    /// Explorer opened a menu for files let go of.
    DropMenu(isize),
    /// The virtual desktops changed.
    Desktops,
    /// The microphone or camera's users changed.
    Calls,
    /// An incoming call's notification came or went.
    Rings,
    Obs,
    /// Pop-outs, copies, calls, downloads or games, as last looked at.
    Looks,
    /// The calendar has been read.
    Meetings,
    /// A Windhawk mod was switched on or off.
    Windhawk,
    /// Wallpaper Engine's `config.json` was written.
    EngineConfig,
    /// The program the PC was kept awake for has ended.
    LetSleep,
    /// A sign-in code came.
    Code,
    /// The pointer rested in the hot corner.
    Corner,
}

impl Later {
    /// Each of these counts, so none stands in for another.
    fn counts_each_time(self) -> bool {
        matches!(self, Later::Switch(_) | Later::DockNumber(_) | Later::WinKey(..) | Later::WindowsStart | Later::WinN | Later::Battery(_) | Later::Tray(_) | Later::Command(_) | Later::Shell(..) | Later::Password(..) | Later::WindowMenu(..) | Later::Hold(_) | Later::DropMenu(_))
    }

    /// False when the app is still held.
    fn run(self, hwnd: HWND) -> bool {
        let ran = match self {
            Later::Wake => with_app(App::on_wake),
            Later::Dial => with_app(App::on_dial),
            Later::Status => with_app(App::on_status),
            Later::Output => with_app(App::watch_output),
            Later::Links => with_app(App::on_links),
            Later::Corner => with_app(App::on_corner),
            Later::Ipc => with_app(App::on_ipc),
            Later::Icons => with_app(App::tray_icons),
            Later::System => with_app(App::dock_status),
            Later::Clipboard => with_app(App::on_clipboard),
            Later::DialMute => with_app(App::on_dial_mute),
            Later::Work => with_app(App::on_work),
            Later::Quiet => with_app(App::quiet),
            Later::FullScreen => with_app(App::note_full_screen),
            Later::Unlocked => with_app(|app| {
                app.reassert_taskbar();
                app.let_go_of_alt_owed();
                app.tour_again();
            }),
            Later::Password(question, password) => with_app(|app| app.password_answer(question, password)),
            Later::TaskbarCreated => with_app(|app| {
                // Our own tray announces itself with this too; only a new
                // taskbar from Explorer is news.
                if !app.taskbar_is_new() {
                    return;
                }
                // A new explorer: Start is taken at its shell again.
                nightsky_win::shell_start::taskbar_created();
                app.wall.shell_lost();
                app.tray.add_again(&app.status());
                nightsky_win::dock::hear_full_screen(app.hwnd, WM_APP_FULL_SCREEN);
                // And the desktops are read from the new one.
                if let Some(desktops) = &app.dock.desktops {
                    desktops.stirred();
                }
                app.taskbar_up();
            }),
            Later::TaskbarState => with_app(App::reassert_taskbar),
            Later::ScreenReader => with_app(|app| app.sync_win_key()),
            Later::Catalog => with_app(App::catalog_arrived),
            Later::SessionGoesOn => with_app(App::session_goes_on),
            Later::Switch(key) => with_app(|app| app.on_switch_key(key)),
            Later::DockNumber(what) => with_app(|app| app.dock_number(what)),
            Later::WinKey(from, time) => with_app(|app| app.on_win_key(from, time)),
            Later::WindowsStart => with_app(App::windows_start_came),
            Later::WinN => with_app(App::on_win_n),
            Later::WinA(time) => with_app(|app| app.on_win_a(time)),
            Later::WinW(what, time) => with_app(|app| app.on_win_w(what, time)),
            Later::WinV => with_app(App::on_win_v),
            Later::Battery(event) => with_app(|app| app.on_battery(event)),
            Later::Tray(event) => tray_event(event),
            Later::Command(command) => with_app(|app| app.on_command(command)),
            Later::Shell(what, window) => with_app(|app| app.on_shell(what, window)),
            Later::Desktops => with_app(App::on_desktops),
            Later::LetSleep => with_app(App::awake_app_ended),
            Later::Code => with_app(App::on_code),
            Later::Calls => with_app(App::on_calls),
            Later::Rings => with_app(App::on_rings),
            Later::Obs => with_app(App::on_obs),
            Later::Looks => with_app(App::on_looks),
            Later::Meetings => with_app(App::look_at_meetings),
            Later::Windhawk => with_app(App::on_windhawk),
            Later::EngineConfig => with_app(App::on_engine_config),
            // Windows' own menu runs a loop of its own, so it opens with the app
            // free: nothing waits on it while it's up.
            Later::WindowNative(window, x, y) => (!busy()).then(|| {
                nightsky_win::window::window_menu(window, (x, y), hwnd.0 as isize);
            }),
            Later::TrayNative => with_app(|app| app.menu_state()).map(|state| {
                let command = tray::show_menu(hwnd, &state);
                ask(hwnd, Later::Command(command));
            }),
            Later::WindowMenu(window, x, y) => with_app(|app| app.window_menu(window, x, y)),
            Later::Hold(event) => with_app(|app| app.on_hold(event)),
            Later::DropMenu(h) => with_app(|app| app.on_drop_menu(h)),
        };
        ran.is_some() || !busy()
    }
}

/// Does `work`, after anything still waiting, so that a run of keys keeps its
/// order. If an action holds the app it waits for a timer: a repost of its own
/// message would spin for as long as the app is held.
fn ask(hwnd: HWND, work: Later) {
    LATER.with(|later| {
        let mut later = later.borrow_mut();
        if work.counts_each_time() || !later.contains(&work) {
            later.push(work);
        }
    });
    run_later(hwnd);
}

fn run_later(hwnd: HWND) {
    let mut waiting = LATER.with(|later| std::mem::take(&mut *later.borrow_mut())).into_iter();
    while let Some(work) = waiting.next() {
        if !work.run(hwnd) {
            LATER.with(|later| {
                let mut later = later.borrow_mut();
                let newer = std::mem::take(&mut *later);
                later.push(work);
                later.extend(waiting);
                later.extend(newer);
            });
            // SAFETY: a timer on our own window.
            unsafe { SetTimer(Some(hwnd), TIMER_LATER, LATER_MS, None) };
            return;
        }
    }
}

/// The tray icon was clicked.
fn tray_event(event: u32) -> Option<()> {
    if event == WM_LBUTTONUP && settings_exe().is_some() {
        return with_app(App::open_settings);
    }
    if event == WM_RBUTTONUP || event == WM_LBUTTONUP || event == WM_CONTEXTMENU {
        return with_app(App::tray_menu);
    }
    Some(())
}

/// Whether a raw input device name is one of the dial's collections
/// (`…_dev_vid&02fff1_pid&0082_…` over Bluetooth LE).
fn from_dial(name: &str) -> bool {
    name.contains(&format!("{:04x}_pid&{:04x}", nightsky_device::VENDOR_ID, nightsky_device::PRODUCT_ID))
}

pub(crate) fn island_options(config: &Config) -> Options {
    Options {
        offset_y: config.island.offset_y,
        dashboard: config.island.enabled && config.island.dashboard,
        weather: config.island.weather,
        weather_city: config.island.weather_city.clone(),
        calm: config.motion().calm(crate::island::windows_animates()),
        glass: crate::island::windows_glass(),
        ui: config.ui_scale(),
        looks: paths::looks(config),
        private: config.island.hide_from_sharing,
        over_full_screen: config.island.activities && config.island.activities_over_full_screen,
        start_close_after: config.start.close_after(),
        start_lively_on_battery: config.start.lively_on_battery,
        dock: crate::island::DockLook::of(&config.dock),
        start_aim: config.start.aim(),
        panels: config.panels.clone(),
        switcher: crate::island::SwitchLook::of(&config.switcher),
        lyrics_offset: config.island.lyrics_offset_ms as f32 / 1000.0,
        spectrum: config.island.spectrum,
        shelf: config.island.shelf,
        monitor: config.island.monitor,
        look: crate::island::IslandLook { at: config.island.at, shift: config.island.shift, screen: crate::island::IslandScreen::parse(&config.island.screen), size: config.island.size_scale() },
        idle_hide: (config.island.idle_hide_s > 0).then(|| std::time::Duration::from_secs(config.island.idle_hide_s.min(3600).into())),
    }
}

/// What the desk's widgets are told of `[desk]`, the theme and motion.
fn desk_settings(config: &Config, options: &Options) -> crate::desk::Settings {
    let d = &config.desk;
    crate::desk::Settings {
        on: d.on,
        was: crate::desk::store::Was {
            on: d.shown(),
            styles: d.styles.clone(),
            seconds: d.seconds,
            hour24: d.hour24(),
            theme: options.looks.all().id.to_string(),
            clock: options.looks.all().clock_style.id().into(),
        },
        curtain_at_start: d.curtain_at_start,
        accent: options.looks.all().widget_accent,
        motion: options.looks.all().motion,
        calm: options.calm,
        city: config.island.weather_city.clone(),
        lyrics_offset: f64::from(options.lyrics_offset),
        calendar_set: !config.integrations.calendar.url.trim().is_empty(),
    }
}

/// The idle screen, as `[desk]` and the theme have it.
fn idle_settings(config: &Config, options: &Options) -> crate::desk::idle::Settings {
    let d = &config.desk;
    crate::desk::idle::Settings { on: d.idle, after: d.idle_after, theme: options.looks.all().clone(), style: d.styles.get("clock").and_then(|s| nightsky_theme::ClockStyle::parse(s)), hour24: d.hour24(), calm: options.calm }
}

/// How wallpaper changes look, from `[wallpaper]` and the theme.
fn wall_look(config: &Config, options: &Options) -> crate::wall::Look {
    crate::wall::Look::of(&config.wallpaper, options.looks.all(), options.calm, crate::island::windows_animates())
}

/// Ends the process if stopping takes too long.
fn limit_stopping() {
    let watching = std::thread::Builder::new().name("nightsky-stop".into()).spawn(|| {
        std::thread::sleep(STOP_LIMIT);
        log::warn("stopping is stuck, ending the process");
        log::ended(&paths::running_mark());
        // SAFETY: ends this process, which is what was asked for.
        unsafe { ExitProcess(1) };
    });
    if let Err(e) = watching {
        log::warn(format!("nothing is watching over stopping: {e}"));
    }
}

/// Windows said something that means it's awake, whether or not it sent a
/// resume message.
fn stirred(hwnd: HWND) {
    if DEVICE.get().is_some_and(|device| device.stirred()) {
        ask(hwnd, Later::Wake);
    }
}

/// Whether the session is locked.
fn locked() -> bool {
    LOCKED.load(Ordering::Acquire)
}

/// Tells the UI thread something, from any thread.
fn post_to_app(message: u32) {
    post_to_app_with(message, WPARAM(0), LPARAM(0));
}

fn post_to_app_with(message: u32, wparam: WPARAM, lparam: LPARAM) {
    let window = HWND(WINDOW.load(Ordering::Acquire) as *mut c_void);
    // SAFETY: posting to our own window; a stale handle only fails.
    let _ = unsafe { PostMessageW(Some(window), message, wparam, lparam) };
}

/// Project Night Sky's lock screen shows the live wallpaper, or stopped: it plays, or not.
pub fn lock_plays() {
    channel::enqueue_lock_plays();
}

/// Something the look is drawn from has come: draw everything again.
pub fn look_again() {
    enqueue(0, "look", nightsky_ipc::json!({ "op": "look", "do": "again" }));
}

/// Runs `f` on the app; `None` if it is not up yet or already in use.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| cell.try_borrow_mut().ok().and_then(|mut app| app.as_mut().map(f)))
}

/// The app is in use further up this thread's stack: an action ran a nested
/// message loop (opening a program, a COM call) and a message came in.
fn busy() -> bool {
    APP.with(|cell| cell.try_borrow_mut().is_err())
}

/// What's known about the window in front.
struct FocusState {
    front: Focus,
    /// The focused window's own app id, as Windows media controls know it.
    app_id: Option<String>,
    /// When the window in front was last looked at (media can start later).
    checked: Instant,
    /// Latest page address reported by the browser extension.
    browser_url: String,
    /// A title changed and a look at it is on its way.
    title_due: bool,
    /// Each program's own name, by file name, read once from its file.
    programs: std::collections::HashMap<String, String>,
    /// Videos and pages popped out of a browser now.
    pop_outs: Vec<nightsky_win::pop_out::PopOut>,
    /// What the browser bridge says of the page in front: views on
    /// (theater, mini) and whether it plays a live stream.
    page_views: Vec<String>,
    page_live: bool,
}

struct App {
    hwnd: HWND,
    engine: Engine,
    sound: Sound,
    device: Arc<device::Shared>,
    tray: Tray,
    island: Island,
    /// Other apps' windows flying to the dock and back.
    fly: crate::island::fly::Fly,
    /// Wallpaper changes with transitions.
    wall: crate::wall::Wall,
    /// Widgets on the desktop (`[desk]`).
    desk: crate::desk::Desk,
    /// The picker's This wallpaper page asked to edit the widgets on this
    /// picture: the editor opens once it shows (until then).
    desk_edit_on: Option<(String, std::time::Instant)>,
    /// Windows let things be see-through when last asked.
    see_through: bool,
    actions: ActionState,
    window_tools: window_tools::WindowTools,
    signals: Arc<Signals>,
    _bluetooth: Option<nightsky_win::bluetooth::BluetoothWatch>,
    battery: BatteryState,
    dial: DialState,
    /// First-run tour step (None when not touring).
    tour: Option<u8>,
    ipc: Option<Arc<Server>>,
    integrations: Integrations,
    scripts: Scripts,
    /// Mods turned on in `[mods]`, each in its own Luau VM.
    mods: Mods,
    /// What mods asked of the app, and the sources only they need.
    modding: modding::ModSide,
    /// The settings app asked for edit mode (dial presses select, not act).
    edit_mode: bool,
    /// Keys the engine has seen go down and not yet up.
    keys_down: std::collections::HashSet<(Hand, nightsky_protocol::Control)>,
    aim: aim::Aim,
    shortcuts: shortcuts::Shortcuts,
    press: mouse::Press,
    audio: audio_devices::AudioDevices,
    players: players::Players,
    /// First run: the dial tour starts when a dial turns up.
    tour_due: bool,
    /// A dial turned up that you'd said you hadn't got, and that's been said.
    dial_noted: bool,
    /// A theme from the Studio is on screen.
    trying: bool,
    dock: DockHost,
    /// What's going on, for the island, and where it comes from.
    activities: activities::Activities,
    sources: sources::Sources,
    /// The quick timer and the stopwatch.
    clocks: clocks::Clocks,
    /// Keeping the PC awake.
    awake: awake::Awake,
    /// Sign-in codes that come with messages.
    codes: codes::Codes,
    /// The clipboard panel and the shortcut sheet.
    boards: board::Boards,
    pointers: Pointers,
    switcher: SwitcherState,
    work: Work,
    password: PasswordWatch,
    focus: FocusState,
    start: Instant,
    /// Typing is on the island (it was checked for a password field when it opened).
    typing_shown: bool,
    /// Who the dial belongs to.
    nav: DialNav,
    press_turn: PressTurn,
    /// Something had the whole screen when last looked.
    full_screen: bool,
    /// What the dial is used for, counted on this PC.
    tally: crate::usage::Tally,
    /// Project Night Sky's own Start: its search, and what its sides show.
    start_page: start::StartPage,
    look: look::QuickLook,
    /// The menu that's open.
    menus: menus::Menus,
    context: context::Context,
    drops: drop_ring::Drops,
    files: files::Files,
    /// Wallpaper sources, Wallpaper Engine and live wallpapers.
    wall_sources: wall_sources::WallSources,
    /// Sets, rotation, history, Keep and Never again, and video files.
    everyday: everyday::Everyday,
}

pub fn run() -> Result<()> {
    // SAFETY: window creation and the message loop on this thread; the hooks
    // and the window live until the loop ends.
    unsafe {
        let mut steps = crate::steps::Steps::new(Instant::now());
        // First: reading the wallpaper for the theme below needs it.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: w!("Project Night Sky"),
            ..Default::default()
        };
        RegisterClassW(&class);
        // Hidden top-level window: message-only windows miss power and taskbar broadcasts.
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("Project Night Sky"),
            w!("Project Night Sky"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        WINDOW.store(hwnd.0 as isize, Ordering::Release);
        // Before anything of Windows' is put away.
        crate::landing::post_guard(hwnd.0 as isize);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Release);
        SHELL_HOOK.store(RegisterWindowMessageW(w!("SHELLHOOK")), Ordering::Release);
        let _ = windows::Win32::UI::WindowsAndMessaging::RegisterShellHookWindow(hwnd);

        let first_run = !paths::config_file().exists();
        let (mut config, config_error) = match paths::load_config() {
            Ok(config) => (config, None),
            Err(e) => (paths::last_good_config().unwrap_or_else(Config::defaults), Some(e)),
        };
        // What a Windhawk mod on does, Project Night Sky leaves to it; watched for changes.
        windhawk_hold::apply(&mut config);
        windhawk_hold::watch(hwnd.0 as isize);
        let options = island_options(&config);
        let theme = options.looks.all().clone();
        let flying = crate::island::fly::Settings::of(&config, options.calm, options.looks.all().motion);
        let looks = wall_look(&config, &options);
        let desk_wants = desk_settings(&config, &options);
        let idle = idle_settings(&config, &options);
        steps.done("settings and theme", Instant::now());
        let island = Island::start(options);
        steps.done("island", Instant::now());
        let fly = crate::island::fly::Fly::start(flying, island.clone());
        steps.done("window motion", Instant::now());
        // Your own cutouts are the transitions' subjects (Ink bleed, Dust).
        crate::wall::mask::set_source(crate::desk::cutout::for_wall);
        let wall = crate::wall::Wall::start(looks, Box::new(work::wall_said));
        steps.done("wallpaper", Instant::now());
        let desk = crate::desk::Desk::start(desk_wants);
        crate::desk::idle::set(idle, &desk);
        crate::lock::set_desk(&desk);
        crate::wallpaper::pose::begin();
        steps.done("desktop", Instant::now());
        // What an earlier version's depth model left, off this thread.
        let _ = std::thread::Builder::new().name("nightsky-cutout-tidy".into()).spawn(crate::desk::cutout::tidy);
        let audio = Audio::new().map_err(|e| log::warn(format!("audio control unavailable: {e}"))).ok();
        steps.done("sound", Instant::now());
        let signals = Arc::new(Signals::default());
        signals.set(&config.island);
        // Held off while Windhawk's own island is on, and watched for it.
        island_windhawk::apply(&island, config.island.enabled);
        island_windhawk::watch(island.clone());
        let watches = start_signals(&island, &signals, hwnd.0 as isize);
        let app_names = config.apps.iter().map(|a| (a.media_names(), a.name.clone())).collect();
        let media_worker = MediaWorker::start(island.clone(), app_names);
        let media_now = media_worker.now.clone();
        steps.done("signals", Instant::now());
        // Widgets ask through the media worker (never a media key) and open
        // only web links, on a thread of their own.
        let asked = media_worker.clone();
        crate::desk::feed::on_ask(move |ask| match ask {
            crate::desk::feed::Ask::Media(command) => asked.send(crate::media_worker::Job::Control(command)),
            crate::desk::feed::Ask::Open(link) if link.starts_with("https://") => {
                let _ = std::thread::Builder::new().name("nightsky-desk-open".into()).spawn(move || nightsky_win::shell::open(&link));
            }
            crate::desk::feed::Ask::Open(_) => {}
            crate::desk::feed::Ask::Run { what, to } => channel::enqueue_widgets(nightsky_ipc::json!({ "op": "widgets", "do": "open", "what": what.word(), "to": to })),
            crate::desk::feed::Ask::Panel => channel::enqueue_widgets(nightsky_ipc::json!({ "op": "widgets", "do": "panel" })),
        });
        media_worker.lyrics.set_on(config.island.enabled && config.island.lyrics);
        let media = Media::new().map_err(|e| log::warn(format!("media controls unavailable: {e}"))).ok();
        steps.done("media", Instant::now());
        let device = device::Shared::new().map_err(|e| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string()))?;
        let _ = DEVICE.set(device.clone());
        let device_thread = device::spawn(device.clone(), hwnd.0 as isize).ok();
        let window = hwnd.0 as isize;
        let output_watch = nightsky_win::volume_watch::watch_output(move || {
            // SAFETY: posting to our own window from a Core Audio thread.
            let _ = PostMessageW(Some(HWND(window as *mut c_void)), WM_APP_OUTPUT, WPARAM(0), LPARAM(0));
        }, move || {
            // SAFETY: posting to our own window from a Core Audio thread.
            let _ = PostMessageW(Some(HWND(window as *mut c_void)), WM_APP_OUTPUTS, WPARAM(0), LPARAM(0));
        })
        .map_err(|e| log::warn(format!("output changes unavailable: {e}")))
        .ok();
        let audio_log = nightsky_win::audio_log::watch(log::info).map_err(|e| log::warn(format!("audio timeline unavailable: {e}"))).ok();
        if let Err(e) = watch::spawn(&paths::config_dir(), hwnd.0 as isize) {
            log::warn(format!("profile watching unavailable: {e}"));
        }
        let ipc = Server::start(enqueue, |trouble| log::warn(format!("local channel: {trouble}")))
        .map_err(|e| log::warn(format!("local channel unavailable: {e}")))
        .ok();
        // Whoever has the widgets on show hears of each change.
        if let Some(ipc) = ipc.clone() {
            desk.on_change(move |list| {
                if ipc.has_subscribers("widgets") {
                    ipc.broadcast("widgets", &nightsky_ipc::json!({ "type": "widgets", "list": list() }));
                }
            });
        }
        let foreground_hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(on_win_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );

        steps.done("dial, watches and channel", Instant::now());
        let integrations = Integrations::new(island.clone());
        let count_use = config.settings.count_use;
        let mut app = App {
            hwnd,
            engine: Engine::new(config),
            sound: Sound::new(audio, media, media_worker, watches.0, output_watch, audio_log),
            device,
            tray: Tray::new(hwnd),
            see_through: nightsky_win::system::see_through(),
            island,
            fly,
            wall,
            desk_edit_on: None,
            desk,
            actions: ActionState::default(),
            window_tools: Default::default(),
            signals,
            _bluetooth: watches.1,
            battery: BatteryState::default(),
            dial: DialState::default(),
            tour: None,
            ipc,
            integrations,
            scripts: Scripts::new(|message| enqueue(0, "script", message)),
            mods: Mods::new(modding::outlets(media_now)),
            modding: Default::default(),
            edit_mode: false,
            keys_down: Default::default(),
            aim: Default::default(),
            shortcuts: Default::default(),
            press: Default::default(),
            audio: Default::default(),
            tour_due: false,
            dial_noted: false,
            trying: false,
            players: players::Players::default(),
            dock: DockHost::new(),
            activities: activities::Activities::default(),
            sources: sources::Sources::default(),
            clocks: clocks::Clocks::default(),
            awake: awake::Awake::default(),
            codes: codes::Codes::default(),
            boards: board::Boards::default(),
            pointers: Pointers::start(hwnd.0 as isize, WM_APP_POINTERS),
            switcher: SwitcherState::default(),
            work: Work::start(),
            password: PasswordWatch::new(),
            focus: FocusState { front: Focus::default(), app_id: None, checked: Instant::now(), browser_url: String::new(), title_due: false, programs: Default::default(), pop_outs: Vec::new(), page_views: Vec::new(), page_live: false },
            start: Instant::now(),
            typing_shown: false,
            nav: DialNav::default(),
            press_turn: PressTurn::default(),
            full_screen: false,
            tally: crate::usage::Tally::new(count_use),
            start_page: Default::default(),
            look: Default::default(),
            menus: Default::default(),
            context: Default::default(),
            drops: Default::default(),
            files: Default::default(),
            wall_sources: Default::default(),
            everyday: Default::default(),
        };
        app.engine.set_typing_memory(paths::load_typing());
        app.tray.add(&app.status());
        if crate::landing::after_crash() {
            log::info("started again after a crash");
            app.island.show(Show::Notice { icon: "refresh".into(), title: "Project Night Sky is back".into(), text: "It stopped by itself · Help in Settings has a report".into() });
        }
        if let Some(e) = &config_error {
            log::error(format!("nightsky.toml has an error, using the last copy that worked: {e}"));
            app.tray.notify("Project Night Sky: nightsky.toml has an error", &short(e), true);
        }
        APP.with(|cell| *cell.borrow_mut() = Some(app));
        steps.done("tray and the rest", Instant::now());
        with_app(App::remember_call_mic);
        autostart::refresh();
        with_app(App::refresh_focus);
        with_app(App::sync_feel);
        steps.done("what is in front", Instant::now());
        with_app(App::wall_sources_start);
        steps.done("wallpaper sources", Instant::now());
        with_app(|app| {
            app.set_switch_keys();
            app.set_volume_keys();
            app.sync_win_drag();
            app.sync_win_key();
            app.sync_files();
            app.sync_look();
            app.mods.sync(app.engine.config());
        });
        steps.done("keys and mods", Instant::now());
        with_app(|app| {
            app.island.on_dock(enqueue_dock);
            app.island.on_start(enqueue_start);
            app.island.on_wall_pick(channel::enqueue_wall_pick);
            app.island.on_overview(channel::enqueue_overview);
            app.island.on_menu(channel::enqueue_menu);
            app.island.on_board(channel::enqueue_board);
            app.copies_settings_changed();
            app.sync_dock();
            app.start_sources();
            app.start_clocks();
            // The island's chip says where a switch lands, from any key or
            // Task View, from the start; and the dial's first ask finds them read.
            let island = &app.engine.config().island;
            if island.enabled && island.desktop_chip {
                app.watch_desktops();
            }
        });
        steps.done("dock and sources", Instant::now());
        if first_run {
            with_app(App::welcome);
        }

        with_app(|app| app.pointers.sync(&theme, app.engine.config().themed_pointers(), true));
        nightsky_win::pointers::watch_session(hwnd);
        nightsky_win::dock::hear_full_screen(hwnd, WM_APP_FULL_SCREEN);
        with_app(|app| app.island.hear_wheel_pointer(hwnd.0 as isize));
        with_app(App::sync_shortcuts);
        with_app(|app| app.look_changed(&theme));
        LOCKED.store(power::session_locked(), Ordering::Release);
        nightsky_win::app_pointers::pause(locked());
        SetTimer(Some(hwnd), TIMER_PUMP, nightsky_win::alt_tab::BEAT_MS, None);
        steps.done("pointers, shortcuts and look", Instant::now());
        log::info(format!("up in {}", steps.line()));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // You closed it, rather than an update.
        if FOR_GOOD.load(Ordering::Acquire) {
            crate::landing::let_go();
        }
        // Explorer gets its Start back, exactly as it was.
        nightsky_win::shell_start::stop();
        limit_stopping();
        nightsky_win::dock::stop_hearing_full_screen(hwnd);
        if let Some(mut app) = APP.with(|cell| cell.borrow_mut().take()) {
            // Windows' own switcher, opened from the dial: nothing else lets go of Alt.
            if app.engine.switching() {
                nightsky_win::input::key_up(switcher::VK_ALT);
            }
            app.tally.usage.save();
            app.let_sleep("Project Night Sky ends");
            app.clear_code(false);
            app.restore_taskbar();
            app.pointers.end();
            nightsky_win::window_tools::restore_all();
            app.tray.remove();
            app.device.shut_down();
        }
        let _ = UnhookWinEvent(foreground_hook);
        if let Some(thread) = device_thread {
            let _ = thread.join();
        }
    }
    Ok(())
}

fn settings_exe() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?.with_file_name(SETTINGS_EXE);
    exe.exists().then_some(exe)
}

/// A program's file name without its `.exe`.
fn exe_stem(exe: &str) -> &str {
    match exe.len().checked_sub(4).filter(|cut| exe.get(*cut..).is_some_and(|end| end.eq_ignore_ascii_case(".exe"))) {
        Some(cut) => &exe[..cut],
        None => exe,
    }
}

/// A pop-out activity's buttons, each done in the pop-out itself. Play /
/// pause is the video pop-out's own Space, as on its wheel. Windows' media
/// controls can't stand in: a browser has one session for all its tabs, and
/// Chromium's follows whichever tab last started to play, so with another tab
/// playing it paused that one (proved in a test Chrome 146). A page's pop-out
/// has no key for it (its keys are the page's), so it has none.
fn pop_out_buttons(hwnd: isize, kind: nightsky_win::pop_out::Kind) -> Vec<activities::Button> {
    use activities::{Button, Does};
    use nightsky_engine::{Action, WindowOp};
    let mut buttons = Vec::new();
    if kind == nightsky_win::pop_out::Kind::Video {
        buttons.push(Button::new("Play / pause", "play", Does::WindowDo(hwnd, Action::parse("keys:space").unwrap_or(Action::None))));
    }
    buttons.push(Button::new("Back to tab", "back", Does::WindowDo(hwnd, Action::Window(WindowOp::BackToTab))));
    buttons.push(Button::new("Close", "close", Does::WindowDo(hwnd, Action::Window(WindowOp::ClosePopOut))));
    buttons
}

/// What shows a window's app: its Store app if it has one, else its program.
fn window_icon(window: &focus::SwitchWindow) -> String {
    window.app_id.as_ref().filter(|id| id.contains('!')).map_or_else(|| window.path.clone().unwrap_or_default(), |id| format!("shell:AppsFolder\\{id}"))
}

fn short(text: &str) -> String {
    text.chars().take(200).collect()
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY (whole function): Win32 calls on our own window.
    unsafe {
        match msg {
            WM_APP_DIAL => ask(hwnd, Later::Dial),
            mouse::WM_APP_MOUSE => {
                if let Some(event) = nightsky_win::mouse::Event::read(wparam.0, lparam.0) {
                    with_app(|app| app.on_mouse(event));
                }
            }
            context::WM_APP_HOLD => {
                if let Some(event) = nightsky_win::hold::Event::read(wparam.0, lparam.0) {
                    ask(hwnd, Later::Hold(event));
                }
            }
            drop_ring::WM_APP_DROP => ask(hwnd, Later::DropMenu(lparam.0)),
            nightsky_win::hotkeys::MESSAGE => {
                with_app(|app| app.on_shortcut(wparam.0 as i32));
            }
            crate::island::WM_WHEEL_POINTER => {
                if let Some(what) = crate::island::WheelPointer::read(wparam.0, lparam.0) {
                    with_app(|app| app.on_wheel_pointer(what));
                }
            }
            WM_APP_STATUS => ask(hwnd, Later::Status),
            WM_APP_OUTPUT => ask(hwnd, Later::Output),
            WM_APP_OUTPUTS => {
                with_app(|app| app.on_outputs());
            }
            WM_APP_LINK => ask(hwnd, Later::Links),
            WM_APP_IPC => ask(hwnd, Later::Ipc),
            WM_APP_RELOAD if wparam.0 == crate::watch::MODS_ONLY => {
                SetTimer(Some(hwnd), TIMER_MODS, RELOAD_SETTLE_MS, None);
            }
            WM_APP_RELOAD => {
                SetTimer(Some(hwnd), TIMER_RELOAD, RELOAD_SETTLE_MS, None);
            }
            WM_APP_SWITCH if wparam.0 & nightsky_win::alt_tab::DOCK_NUMBER != 0 => ask(hwnd, Later::DockNumber(wparam.0)),
            WM_APP_SWITCH => ask(hwnd, Later::Switch(wparam.0)),
            WM_APP_WIN_KEY => ask(hwnd, Later::WinKey(wparam.0, lparam.0 as u32)),
            WM_APP_WIN_LATE => {
                let up = wparam.0 & nightsky_win::alt_tab::LATE_UP != 0;
                if wparam.0 & nightsky_win::alt_tab::LATE_LOST != 0 {
                    let timeline: Vec<String> = nightsky_win::alt_tab::win_timeline().iter().rev().take(8).rev().map(ToString::to_string).collect();
                    log::warn(format!("a Win press lost to Windows: its Win down reached Project Night Sky's hook {} ms late, already up; told as a press, the hook set again; hook heard: {}", lparam.0, timeline.join("; ")));
                } else {
                    log::warn(format!("the Win key ({}, {}) reached Project Night Sky's hook {} ms late", wparam.0 & 0xFFFF, if up { "up" } else { "down" }, lparam.0));
                }
            }
            WM_APP_WINDOWS_START => ask(hwnd, Later::WindowsStart),
            WM_APP_PANEL if wparam.0 == nightsky_win::shell_start::PANEL_CLOCK => ask(hwnd, Later::WinN),
            WM_APP_PANEL if wparam.0 == nightsky_win::shell_start::PANEL_QUICK => ask(hwnd, Later::WinA(lparam.0 as u32)),
            WM_APP_PANEL if wparam.0 == nightsky_win::shell_start::PANEL_CLIPS => ask(hwnd, Later::WinV),
            WM_APP_PANEL if (nightsky_win::shell_start::WALL_NEXT..=nightsky_win::shell_start::WALL_CANCEL).contains(&wparam.0) => ask(hwnd, Later::WinW(wparam.0, lparam.0 as u32)),
            WM_APP_ICONS => ask(hwnd, Later::Icons),
            WM_APP_CATALOG => ask(hwnd, Later::Catalog),
            WM_APP_SYSTEM => ask(hwnd, Later::System),
            WM_SETTINGCHANGE => {
                // Windows repeats these: act once they stop. Light and dark, and the
                // transparency switch, come as the colour set changing.
                let colours = lparam.0 != 0 && windows::core::PCWSTR(lparam.0 as *const u16).to_string().is_ok_and(|s| s == "ImmersiveColorSet");
                let animation = wparam.0 as u32 == SPI_SETCLIENTAREAANIMATION.0;
                if wparam.0 as u32 == SPI_SETDESKWALLPAPER.0 {
                    crate::lock::tell(crate::lock::Tell::Look);
                }
                if colours || animation || wparam.0 as u32 == SPI_SETDESKWALLPAPER.0 {
                    SetTimer(Some(hwnd), TIMER_REPAINT, RELOAD_SETTLE_MS, None);
                }
                if wparam.0 as u32 == windows::Win32::UI::WindowsAndMessaging::SPI_SETSCREENREADER.0 {
                    ask(hwnd, Later::ScreenReader);
                }
                // The taskbar's own settings changed, auto-hide among them.
                if lparam.0 != 0 && windows::core::PCWSTR(lparam.0 as *const u16).to_string().is_ok_and(|s| s == "TraySettings") {
                    ask(hwnd, Later::TaskbarState);
                }
            }
            // Each of these can leave Windows' own pointers showing. The
            // settings go first and Windows loads them after, so wait for that.
            WM_APP_POINTERS => {
                SetTimer(Some(hwnd), TIMER_POINTERS, POINTERS_SETTLE_MS, None);
            }
            WM_DISPLAYCHANGE => {
                SetTimer(Some(hwnd), TIMER_POINTERS, POINTERS_SETTLE_MS, None);
                SetTimer(Some(hwnd), TIMER_POINTERS_AGAIN, POINTERS_AGAIN_MS, None);
                SetTimer(Some(hwnd), TIMER_DISPLAYS, DISPLAYS_SETTLE_MS, None);
            }
            WM_DPICHANGED => {
                SetTimer(Some(hwnd), TIMER_DISPLAYS, DISPLAYS_SETTLE_MS, None);
            }
            WM_WTSSESSION_CHANGE => {
                match wparam.0 {
                    WTS_SESSION_LOCK => {
                        LOCKED.store(true, Ordering::Release);
                        crate::lock::tell(crate::lock::Tell::Locked(true));
                        crate::mods::tell(ModEvent::Lock);
                    }
                    WTS_SESSION_UNLOCK => {
                        LOCKED.store(false, Ordering::Release);
                        crate::lock::tell(crate::lock::Tell::Locked(false));
                        crate::mods::tell(ModEvent::Unlock);
                    }
                    _ => {}
                }
                if matches!(wparam.0, WTS_SESSION_LOCK | WTS_SESSION_UNLOCK) {
                    nightsky_win::app_pointers::pause(wparam.0 == WTS_SESSION_LOCK);
                    with_app(App::wall_playback_changed);
                }
                if wparam.0 == WTS_SESSION_LOCK {
                    nightsky_win::hold::over();
                    nightsky_win::win_drag::forget();
                    ask(hwnd, Later::Quiet);
                }
                if wparam.0 == WTS_SESSION_UNLOCK {
                    SetTimer(Some(hwnd), TIMER_POINTERS, POINTERS_SETTLE_MS, None);
                    SetTimer(Some(hwnd), TIMER_POINTERS_AGAIN, POINTERS_AGAIN_MS, None);
                    nightsky_win::alt_tab::rearm();
                    nightsky_win::mouse::rearm();
                    nightsky_win::hold::rearm();
                    ask(hwnd, Later::Unlocked);
                }
                // A lock isn't among these: it can come with going to sleep.
                if matches!(wparam.0, WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT | WTS_SESSION_LOGON | WTS_SESSION_UNLOCK) {
                    stirred(hwnd);
                }
            }
            WM_APP_AWAKE => ask(hwnd, Later::Wake),
            WM_APP_WORK => ask(hwnd, Later::Work),
            WM_APP_FULL_SCREEN if wparam.0 == nightsky_win::dock::FULL_SCREEN_NEWS => ask(hwnd, Later::FullScreen),
            WM_APP_FULL_SCREEN if wparam.0 == nightsky_win::dock::STATE_NEWS => ask(hwnd, Later::TaskbarState),
            WM_APP_PASSWORD => ask(hwnd, Later::Password(wparam.0, lparam.0 != 0)),
            WM_APP_TRAY => ask(hwnd, Later::Tray((lparam.0 & 0xFFFF) as u32)),
            WM_APP_DESKTOPS => ask(hwnd, Later::Desktops),
            WM_APP_CORNER => ask(hwnd, Later::Corner),
            WM_APP_CALLS => ask(hwnd, Later::Calls),
            WM_APP_RINGS => ask(hwnd, Later::Rings),
            WM_APP_OBS => ask(hwnd, Later::Obs),
            WM_APP_LOOKS => ask(hwnd, Later::Looks),
            WM_APP_MEETINGS => ask(hwnd, Later::Meetings),
            WM_APP_WINDHAWK => ask(hwnd, Later::Windhawk),
            WM_APP_ENGINE_CONFIG => ask(hwnd, Later::EngineConfig),
            WM_APP_LET_SLEEP => ask(hwnd, Later::LetSleep),
            WM_APP_CODE => ask(hwnd, Later::Code),
            WM_APP_LOOK => {
                with_app(|app| app.on_look(wparam.0));
            }
            WM_APP_WINDOW_MENU => ask(hwnd, Later::WindowMenu(wparam.0 as isize, (lparam.0 & 0xFFFF) as u16 as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32)),
            WM_TIMER if wparam.0 == TIMER_PUMP => {
                nightsky_win::alt_tab::pump_beat();
                // Whatever a lost wake-up left behind.
                with_app(App::drain);
                with_app(App::windhawk_switcher_check);
            }
            WM_TIMER => {
                let _ = KillTimer(Some(hwnd), wparam.0);
                let ran = match wparam.0 {
                    TIMER_GESTURE => with_app(App::on_tick),
                    TIMER_FOCUS => with_app(App::refresh_focus),
                    TIMER_RELOAD => with_app(App::reload),
                    TIMER_MODS => with_app(|app| {
                        app.mods.sync(app.engine.config());
                        app.sync_shortcuts();
                    }),
                    TIMER_NOW_PLAYING => with_app(App::show_now_playing),
                    TIMER_PLAYER => with_app(App::player_tick),
                    TIMER_FOCUS_DONE => with_app(App::focus_due),
                    TIMER_ACTIVITIES => with_app(App::activities_tick),
                    TIMER_SOURCES => with_app(App::sources_tick),
                    TIMER_COUNTDOWN => with_app(App::countdown_due),
                    TIMER_AWAKE => with_app(App::awake_due),
                    TIMER_CODE => with_app(|app| app.clear_code(true)),
                    TIMER_START => with_app(App::start_tick),
                    TIMER_FILES => with_app(App::files_tick),
                    TIMER_MENU => with_app(App::menu_due),
                    TIMER_CONTEXT => with_app(App::context_due),
                    TIMER_DROP => with_app(App::drop_due),
                    TIMER_WIN_GUARD => with_app(|app| app.win_guard(150)),
                    TIMER_WIN_GUARD_LATE => with_app(|app| app.win_guard(500)),
                    TIMER_TOUR => with_app(|app| app.tour_step(None)),
                    TIMER_TRY => with_app(App::end_try),
                    TIMER_REPAINT => with_app(App::repaint),
                    TIMER_LOOK => with_app(App::end_look),
                    TIMER_LIGHT_DARK => with_app(App::light_dark_due),
                    TIMER_SWITCH => with_app(App::switch_tick),
                    TIMER_SAME_APP => with_app(App::note_same_app),
                    TIMER_OVERVIEW => with_app(App::overview_again),
                    TIMER_OVERVIEW_LOST => with_app(App::overview_lost),
                    TIMER_DOCK => with_app(App::dock_refresh),
                    TIMER_TITLE => with_app(App::title_tick),
                    TIMER_AIM => with_app(App::aim_tick),
                    TIMER_HOLD => with_app(App::hold_elapsed),
                    TIMER_AUDIO => with_app(App::audio_tick),
                    TIMER_OUTPUTS => with_app(App::outputs_settled),
                    TIMER_STRANDED => with_app(App::audio_stranded),
                    TIMER_BRIGHTNESS => with_app(App::brightness_tick),
                    TIMER_NAV => with_app(App::nav_tick),
                    TIMER_POINTERS | TIMER_POINTERS_AGAIN => with_app(App::show_pointers),
                    TIMER_DISPLAYS => with_app(App::displays_changed),
                    TIMER_PASSWORD_ASK => with_app(App::ask_password),
                    TIMER_PASSWORD_LATE => with_app(App::password_late),
                    TIMER_LATER => {
                        run_later(hwnd);
                        Some(())
                    }
                    _ => Some(()),
                };
                // Came while an action was still running: once is all a timer
                // fires, so ask again shortly instead of losing it.
                if ran.is_none() && busy() {
                    SetTimer(Some(hwnd), wparam.0, 15, None);
                }
            }
            WM_TIMECHANGE => {
                SetTimer(Some(hwnd), TIMER_LIGHT_DARK, RELOAD_SETTLE_MS, None);
            }
            WM_POWERBROADCAST => {
                if wparam.0 as u32 == PBT_APMSUSPEND {
                    // Straight to the dial: during sleep from the dial the app is busy.
                    if let Some(device) = DEVICE.get() {
                        device.suspend();
                    }
                    crate::mods::tell(ModEvent::Sleep);
                    ask(hwnd, Later::Quiet);
                } else if matches!(wparam.0 as u32, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) {
                    if let Some(device) = DEVICE.get() {
                        device.wake();
                    }
                    crate::mods::tell(ModEvent::Wake);
                    ask(hwnd, Later::Wake);
                } else if wparam.0 as u32 == PBT_POWERSETTINGCHANGE {
                    ask(hwnd, Later::Battery(power::battery_event(lparam.0)));
                    stirred(hwnd);
                } else if wparam.0 as u32 == PBT_APMPOWERSTATUSCHANGE {
                    stirred(hwnd);
                }
                return LRESULT(1);
            }
            WM_CLIPBOARDUPDATE => ask(hwnd, Later::Clipboard),
            WM_INPUT => {
                match nightsky_win::keyboard::read(lparam.0) {
                    Some(Raw::CapsLock(on)) => {
                        with_app(|app| {
                            if Signals::on(&app.signals.caps_lock) {
                                app.island.show(signals::lock_chip("Caps Lock", on));
                            }
                        });
                    }
                    Some(Raw::NumLock(on)) => {
                        with_app(|app| {
                            if Signals::on(&app.signals.num_lock) {
                                app.island.show(signals::lock_chip("Num Lock", on));
                            }
                        });
                    }
                    Some(Raw::Media { usage: MUTE, device }) if from_dial(&device) => ask(hwnd, Later::DialMute),
                    Some(Raw::Media { usage: VOLUME_UP | VOLUME_DOWN, device }) => {
                        with_app(|app| app.on_volume_report(&device));
                    }
                    _ => {}
                }
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    log::info("Windows is ending the session");
                    log::ended(&paths::running_mark());
                    with_app(|app| app.tally.usage.save());
                    dock_host::session_ending();
                    if let Some(device) = DEVICE.get() {
                        device.suspend();
                    }
                } else {
                    ask(hwnd, Later::SessionGoesOn);
                }
            }
            WM_CLOSE => {
                FOR_GOOD.store(wparam.0 == crate::landing::FOR_GOOD, Ordering::Release);
                let _ = DestroyWindow(hwnd);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ if msg != 0 && msg == TASKBAR_CREATED.load(Ordering::Acquire) => ask(hwnd, Later::TaskbarCreated),
            // Windows opened, closed or asked for attention.
            _ if msg != 0 && msg == SHELL_HOOK.load(Ordering::Acquire) => ask(hwnd, Later::Shell(wparam.0, lparam.0)),
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
        LRESULT(0)
    }
}

/// Foreground changes.
unsafe extern "system" fn on_win_event(_hook: HWINEVENTHOOK, _event: u32, hwnd: HWND, _id_object: i32, _id_child: i32, _thread: u32, _time: u32) {
    // SAFETY: sets a timer on our own window.
    unsafe {
        let window = HWND(WINDOW.load(Ordering::Acquire) as *mut c_void);
        SetTimer(Some(window), TIMER_FOCUS, FOCUS_SETTLE_MS, None);
        // Windows' own Start took the front: was it a Win press the hook heard?
        if nightsky_win::alt_tab::is_windows_start(hwnd.0 as isize) {
            let _ = PostMessageW(Some(window), WM_APP_WINDOWS_START, WPARAM(0), LPARAM(0));
        }
    }
}

impl App {
    fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn on_dial(&mut self) {
        for (at, message) in self.device.take_messages() {
            if matches!(message, Message::Input { .. }) {
                crate::desk::idle::touched();
            }
            if let Message::Input { control, pressed } = message {
                let at = at.saturating_duration_since(self.start).as_millis() as u64;
                self.on_input(control, pressed, at);
            }
        }
        self.schedule_tick();
    }

    /// One dial event, from the dial or simulated over the local channel.
    fn on_input(&mut self, control: nightsky_protocol::Control, pressed: bool, at: u64) {
        self.on_hand(Hand::Dial, control, pressed, at);
    }

    /// Follows the pointer while a wheel is up that it can aim at.
    pub(super) fn sync_aim(&mut self) {
        self.aim.sync(self.engine.aiming());
        if self.aim.on() {
            self.later(TIMER_AIM, aim::EVERY_MS);
        }
    }

    /// One event from any hand. Only the dial sends the click after a press and
    /// turn, and only the dial steers Settings.
    fn on_hand(&mut self, hand: Hand, control: nightsky_protocol::Control, pressed: bool, at: u64) {
        let dial = hand == Hand::Dial;
        if dial && self.press_turn.ends_with(control, pressed) {
            return;
        }
        if dial && (self.look_hand(control, pressed) || self.files_hand(control, pressed)) {
            return;
        }
        // Welcome waits to see it work. Settings doesn't move on these.
        if !dial && pressed && self.listened_to("input") {
            self.broadcast("input", &json!({ "type": "hand", "hand": format!("{hand:?}").to_lowercase() }));
        }
        // `right`: which way the knob turned (both ways share one control name).
        let right = matches!(control, nightsky_protocol::Control::KnobRight | nightsky_protocol::Control::KnobPressRight);
        let open = self.engine.holds_dial();
        // Settings moves around itself on these.
        if dial && self.listened_to("input") && reaches_settings(self.nav.on(), open) {
            self.broadcast("input", &json!({ "type": "input", "control": control_name(control), "pressed": pressed, "right": right }));
        }
        // Mods only watch the dial, and not while one of Project Night Sky's own surfaces has it.
        if dial && reaches_settings(self.nav.on(), open) {
            self.mods.send(ModEvent::Dial { control: control_name(control), pressed, right });
        }
        let held = !pressed && self.keys_down.contains(&(hand, control));
        let driving = self.nav.on();
        match self.nav.route(control, pressed, held, open) {
            Route::Island(step) => {
                self.nav_awake();
                self.island.show(Show::Nav(step));
                return;
            }
            Route::Swallowed => {
                self.nav_awake();
                return;
            }
            Route::Type => {
                self.nav_awake();
                self.start_type(at);
                return;
            }
            Route::Leaves => self.island.show(Show::Nav(Nav::Leave)),
            Route::Engine if driving => self.nav_awake(),
            Route::Engine => {}
        }
        if dial && stays_with_settings(self.editing(), open, control, held) {
            return;
        }
        if !control.is_rotation() {
            if pressed {
                self.keys_down.insert((hand, control));
            } else {
                self.keys_down.remove(&(hand, control));
            }
        }
        // Media may have started since the window came to front; and the App
        // wheel marks views (full screen) that change without a window event.
        let app_wheel = pressed && control == nightsky_protocol::Control::SideRightLower;
        if app_wheel || self.focus.checked.elapsed() > Duration::from_millis(1500) {
            self.update_focus(false);
        }
        self.tally.cause = match control {
            nightsky_protocol::Control::KnobPress => "click",
            c if c.is_rotation() => "turn",
            _ => "key",
        };
        let effects = self.engine.on_input_from(hand, control, pressed, at);
        self.apply(effects);
    }

    /// Whatever waits in the queues, in case the message saying so was lost:
    /// they only post one when they go from empty to not.
    fn drain(&mut self) {
        self.on_dial();
        self.on_ipc();
        self.on_work();
    }

    fn on_tick(&mut self) {
        self.drain();
        self.tally.cause = "time";
        let effects = self.engine.tick(self.now());
        self.apply(effects);
        self.schedule_tick();
    }

    /// One timer for the engine's next deadline (hold, double tap, panic).
    fn schedule_tick(&self) {
        // SAFETY: timers on our own window.
        unsafe {
            match self.engine.next_deadline() {
                Some(deadline) => {
                    let wait = deadline.saturating_sub(self.now()).clamp(1, u32::MAX as u64) as u32;
                    SetTimer(Some(self.hwnd), TIMER_GESTURE, wait, None);
                }
                None => {
                    let _ = KillTimer(Some(self.hwnd), TIMER_GESTURE);
                }
            }
        }
    }

    fn refresh_focus(&mut self) {
        self.update_focus(false);
        self.look_near();
        self.dock_changed();
        let game = crate::fullscreen::game(nightsky_win::window::front());
        nightsky_win::alt_tab::leave_to_windows(game);
        nightsky_win::win_drag::stand_aside(game);
        self.sync_shell_pass();
        self.note_windows_switcher();
        self.note_same_app();
        self.note_full_screen();
        self.corner_aside();
    }

    /// News from the shell. Which of it changes what's on the dock: anything
    /// else, like a media key, costs nothing here.
    fn on_shell(&mut self, what: usize, window: isize) {
        if matches!(what, HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED | HSHELL_WINDOWREPLACED)
            && let Some(desktops) = &self.dock.desktops
        {
            desktops.stirred();
        }
        if matches!(what, HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED | HSHELL_WINDOWREPLACED) {
            self.same_app_soon();
            self.overview_soon();
        }
        // One sent to another screen from all windows got there.
        if what == HSHELL_MONITORCHANGED {
            self.overview_soon();
        }
        match what {
            HSHELL_REDRAW => {
                // A flash blinks off this way, about every half second, and
                // ends this way too: it's over only if it doesn't blink on again.
                if self.dock.flashing.contains(&window) {
                    self.dock.flash_off.entry(window).or_insert_with(std::time::Instant::now);
                    self.dock_changed();
                }
                self.title_changed(window);
            }
            HSHELL_FLASH => {
                self.dock.flash_off.remove(&window);
                if self.dock.flashing.insert(window) {
                    self.dock_changed();
                }
            }
            HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED if self.mods.wants(if what == HSHELL_WINDOWCREATED { crate::mods::Kind::WindowOpened } else { crate::mods::Kind::WindowClosed }) => {
                // Only the id: the mods' thread reads the rest.
                self.mods.send(if what == HSHELL_WINDOWCREATED { ModEvent::WindowOpened(crate::mods::WindowInfo { id: window, ..Default::default() }) } else { ModEvent::WindowClosed { id: window, exe: String::new() } });
                self.note_full_screen();
                self.dock_changed();
            }
            HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED | HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED | HSHELL_WINDOWREPLACED | HSHELL_MONITORCHANGED => {
                self.note_full_screen();
                self.dock_changed();
            }
            _ => {}
        }
    }

    /// A window on the taskbar changed its title: the one in front may mean a
    /// new context (a browser's tab), and the dock's previews show titles.
    fn title_changed(&mut self, window: isize) {
        // SAFETY: no arguments.
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        if (window == front || self.docks(window)) && !std::mem::replace(&mut self.focus.title_due, true) {
            self.later(TIMER_TITLE, TITLE_SETTLE_MS);
        }
    }

    fn title_tick(&mut self) {
        self.focus.title_due = false;
        self.update_focus(false);
        self.dock_titles();
    }

    /// Everything on screen comes down, the switcher first: it holds Alt+Tab,
    /// and Windows' own one, opened from the dial, holds Alt for real. What the
    /// engine has open goes as well: nobody can see it to use it.
    pub(super) fn quiet(&mut self) {
        // Sleep or lock: a wallpaper change lands now, with no cover left up.
        self.wall.abrupt();
        self.island.show(Show::WallPick(crate::island::WallShow::Close));
        self.everyday_picker(false);
        let effects = self.engine.quiet();
        self.apply(effects);
        self.schedule_tick();
        // Whatever is in front now stays there, above all what just took the screen.
        self.switch_leave();
        self.nav_leave(false);
        self.island.show(Show::Quiet);
    }

    /// Notices a window taking the screen, which overlays make way for, and
    /// giving it back. Dock news goes on as ever.
    fn note_full_screen(&mut self) {
        let taken = crate::fullscreen::taken(nightsky_win::window::front());
        if std::mem::replace(&mut self.full_screen, taken) != taken {
            self.island.show(Show::Covered(taken));
            self.corner_aside();
            crate::mod_overlays::hush(taken);
            self.sources_stirred();
            self.dock_changed();
            if taken {
                self.quiet();
            } else {
                self.tour_again();
            }
        }
    }

    /// Quiet took the tour off the island: the step it was on comes back.
    fn tour_again(&mut self) {
        if self.tour.is_some() {
            self.tour_step(self.tour);
        }
    }

    /// Looks at the window in front: its app, whether it plays media, whether
    /// it is a game. `force` re-matches even when nothing seems to change.
    fn update_focus(&mut self, force: bool) {
        self.focus.checked = Instant::now();
        let Some((hwnd, exe, title)) = focus::foreground() else { return };
        let browser = self.engine.is_browser(&exe);
        // A browser's pop-out is a window of its own: the page address the
        // bridge reports is its tab's, not this window's.
        let pop_out = if browser { nightsky_win::pop_out::of(hwnd, &self.engine.config().settings.browsers).map(|p| p.kind.name().to_string()) } else { None };
        let url = if browser && pop_out.is_none() { self.focus.browser_url.clone() } else { String::new() };
        let app_id = focus::window_app_id(hwnd);
        let playing = self.playing_in(&exe, &title, app_id.as_deref(), browser);
        let game = fullscreen::exclusive() || focus::looks_like_game(hwnd);
        let program = self.program_name(hwnd, &exe);
        let class = focus::class(hwnd);
        let views = self.views_of(hwnd, &exe, browser);
        let live = browser && self.focus.page_live;
        let pop_out = pop_out.unwrap_or_default();
        let now_focused = Focus { window: hwnd, exe, title, url, playing, game, program, class, pop_out, views, live };
        let moved = now_focused != self.focus.front;
        if now_focused == self.focus.front && !force {
            return;
        }
        self.focus.front = now_focused;
        self.focus.app_id = app_id;
        *script::FOCUS.lock().unwrap_or_else(|p| p.into_inner()) = (self.focus.front.exe.clone(), self.focus.front.title.clone(), self.focus.front.url.clone());
        if moved {
            let f = &self.focus.front;
            let fullscreen = f.views.iter().any(|v| v == "fullscreen");
            let event = FocusEvent { id: f.window, exe: f.exe.clone(), program: f.program.clone(), title: f.title.clone(), class: f.class.clone(), url: f.url.clone(), game: f.game, fullscreen };
            self.mods_focus(event);
        }
        self.tally.cause = "window";
        let mut effects = self.engine.set_focus(&self.focus.front);
        // An app that shows views in windows of their own (Venuta's mini
        // player): which are open is known once the app is.
        let shown = self.app_views_shown();
        if !shown.is_empty() {
            self.focus.front.views.extend(shown);
            effects.extend(self.engine.set_focus(&self.focus.front));
        }
        self.sync_shortcuts();

        if !effects.is_empty() {
            self.apply(effects);
        }
        self.follow_tab();
        self.sync_feel();
    }

    /// The views on in a window: full screen, a video of this browser popped
    /// out, and what the browser bridge says of the page (theater, mini).
    fn views_of(&self, hwnd: isize, exe: &str, browser: bool) -> Vec<String> {
        let mut views = Vec::new();
        if nightsky_win::window::full_screen(hwnd) {
            views.push("fullscreen".to_string());
        }
        if browser {
            if self.focus.pop_outs.iter().any(|p| p.exe.eq_ignore_ascii_case(exe)) {
                views.push("pip".to_string());
            }
            views.extend(self.focus.page_views.iter().cloned());
        }
        views
    }

    /// A video or page popped out of a browser is a live activity while it
    /// floats, with Back to tab and Close (the pop-out's own buttons) and, for
    /// a video, Play / pause. From any app, through the island and Tools >
    /// Activities.
    fn pop_outs_changed(&mut self) {
        if !self.engine.config().island.activities {
            return;
        }
        let ids: Vec<String> = self.focus.pop_outs.iter().map(|p| format!("popout:{:x}", p.hwnd)).collect();
        for old in self.activities_from("popout:") {
            if !ids.contains(&old) {
                self.activity_gone(&old);
            }
        }
        for (pop_out, id) in self.focus.pop_outs.clone().into_iter().zip(ids) {
            let (hwnd, exe) = (pop_out.hwnd, pop_out.exe);
            if self.activity_running(&id) {
                continue;
            }
            let mut a = activities::Activity::new(id, activities::Kind::State, "Pop-out");
            a.icon = "pip".into();
            a.app = Some(exe.clone());
            let floats = match pop_out.kind {
                nightsky_win::pop_out::Kind::Video => "A video floats on top",
                nightsky_win::pop_out::Kind::Page => "A page floats on top",
            };
            a.detail = self.playing_title_of(&exe).unwrap_or_else(|| floats.into());
            a.stale = Duration::from_secs(24 * 3600);
            a.buttons = pop_out_buttons(hwnd, pop_out.kind);
            self.activity(a);
        }
    }

    /// What a program plays now, as Windows' media controls name it.
    fn playing_title_of(&self, exe: &str) -> Option<String> {
        let mut names = self.engine.media_names_for_exe(exe);
        let stem = exe_stem(exe).to_lowercase();
        names.push(stem);
        self.sound.worker.session_of(&names).map(|s| s.info.title).filter(|t| !t.is_empty())
    }

    /// The views of the app in front that are open now, by their windows'
    /// titles (exact) and whether those stay on top.
    fn app_views_shown(&self) -> Vec<String> {
        let Some(rules) = self.engine.app_views() else { return Vec::new() };
        let windows = focus::titled_windows_of(&self.focus.front.exe);
        let mut shown: Vec<String> = rules
            .iter()
            .filter(|(_, rule)| windows.iter().any(|(_, title, top)| title == &rule.title && (*top || !rule.on_top)))
            .map(|(name, _)| name.clone())
            .collect();
        shown.sort();
        shown
    }

    /// The videos popped out of a browser now, as looks.rs found them: a
    /// change is taken up at once.
    pub(super) fn pop_outs_now(&mut self, now: Vec<nightsky_win::pop_out::PopOut>) {
        if now != self.focus.pop_outs {
            self.focus.pop_outs = now;
            self.pop_outs_changed();
            self.update_focus(true);
        }
    }

    /// A program's own name (Snipping Tool, Zen Browser), from its file; read
    /// once for each program.
    fn program_name(&mut self, hwnd: isize, exe: &str) -> String {
        let key = exe.to_lowercase();
        if let Some(name) = self.focus.programs.get(&key) {
            return name.clone();
        }
        let path = focus::path_of_window(hwnd);
        let name = path.as_deref().and_then(nightsky_win::focus::description).unwrap_or_else(|| {
            let mut c = exe_stem(exe).chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        });
        self.focus.programs.insert(key, name.clone());
        name
    }

    /// A program's name as you know it: its app entry's, else its file name.
    fn app_name(&self, exe: &str) -> String {
        self.named(None, exe)
    }

    /// An app's name: yours for it, then its own, then its file's.
    fn named(&self, path: Option<&str>, exe: &str) -> String {
        let entry = self.engine.config().apps.iter().find(|a| a.matcher.exe.as_ref().is_some_and(|e| e.0.iter().any(|x| x.eq_ignore_ascii_case(exe))));
        if let Some(app) = entry {
            return app.name.clone();
        }
        path.and_then(nightsky_win::focus::description).unwrap_or_else(|| {
            let mut c = exe_stem(exe).chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        })
    }

    fn later(&self, timer: usize, ms: u32) {
        // SAFETY: a timer on our own window.
        unsafe {
            SetTimer(Some(self.hwnd), timer, ms, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::activities::Does;
    use super::{exe_stem, island_options, pop_out_buttons};
    use nightsky_engine::{Action, Config, WindowOp};
    use nightsky_win::pop_out::Kind;

    #[test]
    fn starts_idle_life_on_battery_saver_reaches_the_island() {
        assert!(!island_options(&Config::defaults()).start_lively_on_battery, "it rests by default");
        let kept = Config::parse("[start]
lively_on_battery = true
").unwrap();
        assert!(island_options(&kept).start_lively_on_battery);
    }

    #[test]
    fn where_panels_and_start_stand_reaches_the_island() {
        use nightsky_engine::{Aim, Along};
        let o = island_options(&Config::parse("[panels.quick]
at = \"right\"
[start]
at = \"left\"
shift = 8
").unwrap());
        assert_eq!(o.panels.quick.at, Along::Right);
        assert_eq!(o.start_aim, Aim { at: Along::Left, shift: 8 });
    }

    #[test]
    fn the_motion_setting_reaches_the_island() {
        let calm = |file: &str| island_options(&Config::parse(file).unwrap()).calm;
        assert!(!calm("[motion]\nmode = \"lively\"\n"), "Lively moves whatever Windows says");
        assert!(calm("[motion]\nmode = \"calm\"\n"));
        assert!(!calm("[island]\ncalm_wheel = true\n"), "an older file's Calm wheels no longer calms everything");
        assert!(!calm(""), "Lively by default, whatever Windows' animation effects say");
        assert_eq!(calm("[motion]\nmode = \"windows\"\n"), !crate::island::windows_animates(), "Follow Windows follows them");
    }

    #[test]
    fn a_video_pop_out_plays_and_pauses_by_its_own_space_never_the_media_controls() {
        let buttons = pop_out_buttons(0x42, Kind::Video);
        let labels: Vec<&str> = buttons.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(labels, ["Play / pause", "Back to tab", "Close"]);
        // In the pop-out itself, which comes forward first: the media controls
        // would reach whichever tab last started to play.
        assert_eq!(buttons[0].does, Does::WindowDo(0x42, Action::Keys(vec![0x20])));
        assert_eq!(buttons[1].does, Does::WindowDo(0x42, Action::Window(WindowOp::BackToTab)));
        assert_eq!(buttons[2].does, Does::WindowDo(0x42, Action::Window(WindowOp::ClosePopOut)));
    }

    #[test]
    fn a_page_pop_out_has_no_play_pause_as_nothing_reaches_its_video() {
        let buttons = pop_out_buttons(0x42, Kind::Page);
        let labels: Vec<&str> = buttons.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(labels, ["Back to tab", "Close"]);
        assert!(buttons.iter().all(|b| matches!(b.does, Does::WindowDo(0x42, _))));
    }

    #[test]
    fn the_ending_goes_whatever_its_case() {
        assert_eq!(exe_stem("Code.exe"), "Code");
        assert_eq!(exe_stem("CODE.EXE"), "CODE");
        assert_eq!(exe_stem("Program.Exe"), "Program");
        assert_eq!(exe_stem("notes"), "notes");
        assert_eq!(exe_stem("é"), "é");
        assert_eq!(exe_stem(".exe"), "");
    }
}

