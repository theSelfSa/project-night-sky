//! The island's thread: one loop that sleeps until something is due, takes what
//! was asked for and what the pointer did, brings windows up and draws a frame.

use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetForegroundWindow, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT, TranslateMessage, WM_QUIT,
};
use windows::core::w;

use super::looks::{Looks, Part};
use super::motion::GRACE_MS;
use super::nav::{Goal, Nav};
use super::pacer::Pacer;
use super::place::{DWELL_MS, Place, cursor, dock_place, dock_pressed, on_screen, panel_window, placement, pointer_inside, pointer_on_strip, screen_place, to_canvas, buttons, new_press, outside, screen_dock_place};
use super::surface::{Device, RETRY, Surface, hide_window, pixels, show_window};
use super::weather::{LoadSampler, fetch_weather};
use super::windows::{CLICK, DOCK_DOWN, DRAGS, ISLAND_DRAGS, STRIP_DOWN, OTHER_INPUT, OtherInput, other_dock_proc, ESCAPE_HOTKEY, PASSED, DOCK_DROP, DOCK_CLICK, DOCK_POINTER, DOCK_WHEEL, HOVERED, PANEL_CLICK, PANEL_DOWN, PANEL_KEYS, PANEL_WHEEL, PANEL_POINTER, SWITCH_POINTER, SWITCH_PRESS, SWITCH_WHEEL, WHEEL, WHEEL_POINTER_TO, dock_proc, input_window, panel_proc, proc, stage_proc, strip_proc, switch_proc, window};
use super::dock::Dock;
use super::switcher::SwitchHit;
use super::{CANVAS_W, Island, MediaCommand, Options, Show, art, dock, gfx, panel, scene, stack};

/// GPU objects are released after this long with nothing on screen.
/// How long a file is held over an app on the dock before its window comes up.
const DRAG_RAISE_MS: u64 = 600;
const RELEASE_AFTER: Duration = Duration::from_secs(120);
/// Overdue this many times in a row isn't chance.
const HURRIED: u32 = 1000;
/// From then on it waits this long at least; what's heard still wakes it at once.
const HURRIED_WAIT_MS: u32 = 250;
/// Alt+Tab held still: enough for the live pictures in it.
const STACK_STILL_FRAME: f64 = 1.0 / 30.0;
/// The graphics card is let go of after this long without the stack. It's slow
/// to open and heavy to hold, so it's opened by the first Alt+Tab and no sooner.
const CARD_AFTER: Duration = Duration::from_secs(6 * 60);
/// The wheel's renderer goes this soon after it was last used: its worker threads
/// spin for as long as they're there, and it starts again in a blink.
const STAGE_AFTER: Duration = Duration::from_secs(20);
/// How long the dashboard stays up for the dial after its last turn or click:
/// longer than the app takes to leave by itself.
const NAV_KEEP: Duration = Duration::from_secs(25);
/// How often the weather is fetched, and how soon again after it failed.
const WEATHER_EVERY: Duration = Duration::from_secs(30 * 60);
const WEATHER_AGAIN: Duration = Duration::from_secs(2 * 60);
/// How long what a command opened stays up without the pointer.
const HELD_OPEN: Duration = Duration::from_secs(12);

/// Whether to fetch the weather now: it's wanted, and was last fetched (or
/// last tried, a failure counting back from the half hour) long enough ago.
fn weather_due(wanted: bool, at: Option<Instant>, now: Instant) -> bool {
    wanted && at.is_none_or(|t| now.saturating_duration_since(t) > WEATHER_EVERY)
}

/// Tells the app what the pointer did on the switcher, as its keys do.
fn tell_switcher(what: usize) {
    let to = WHEEL_POINTER_TO.load(std::sync::atomic::Ordering::Acquire);
    // SAFETY: posts to the app's own window, if it has said which that is.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(windows::Win32::Foundation::HWND(to as *mut _)), nightsky_win::alt_tab::SWITCH_MESSAGE, windows::Win32::Foundation::WPARAM(what), windows::Win32::Foundation::LPARAM(0)) };
}

/// Runs the island until its thread is told to end.
pub(super) fn run(rx: Receiver<Show>, island: Island, options: Options) {
    let Some(mut overlay) = Overlay::new(rx, island, options) else { return };
    while overlay.turn() {}
}

/// When each frame of the wheel's window was begun, had its live pictures in
/// place, was drawn, and was handed over, for checks.
#[cfg(test)]
pub(super) static STAGE_FRAMES: std::sync::Mutex<Vec<[f64; 4]>> = std::sync::Mutex::new(Vec::new());

struct Overlay {
    rx: Receiver<Show>,
    island: Island,
    options: Options,
    strip: Option<windows::Win32::Foundation::HWND>,
    strip_at: Option<(i32, i32, i32, i32)>,
    /// The files held on the island's shelf, as kept between runs, and
    /// whether the hover strip takes files dropped on it now.
    shelf: super::shelf::FileShelf,
    shelf_taken: bool,
    /// A window has the screen to itself.
    covered: bool,
    /// A clear window under the wheel's, for the switcher's live pictures.
    previews: Option<windows::Win32::Foundation::HWND>,
    /// All windows at once: its key window and the clear window a carried
    /// window's picture is in, made the first time; and whether it's up.
    over_key: Option<windows::Win32::Foundation::HWND>,
    over_up: bool,
    over_named: String,
    stage_window: Surface,
    stage_at: (i32, i32),
    stage_hidden_at: Instant,
    stack_window: Surface,
    /// Whether it's waiting at its smallest; none while there's no device.
    stack_rested: Option<bool>,
    stack_hidden_at: Instant,
    dock_window: Surface,
    panel_window: Surface,
    panel: panel::Panel,
    panel_key: Option<String>,
    /// The window that had the keyboard before a password box took it.
    panel_typing: Option<isize>,
    panel_at: Option<(i32, i32)>,
    /// The tray icon the pointer was last on.
    tray_hover: Option<(isize, u32)>,
    /// The app a file is being dragged over: since when, and whether it's up.
    drag_over: Option<(String, Instant, bool)>,
    /// The docks on the other screens.
    others: Vec<OtherDock>,
    /// The other screen's dock the open panel came from; none: the main one.
    panel_screen: Option<isize>,
    /// The window last in front, and whether it's Windows' Start menu.
    front_seen: (isize, bool),
    /// A mouse button was down at the last look.
    buttons_down: bool,
    /// The window in front when the panel opened: another coming to the front
    /// puts the panel away, as a flyout goes when you switch away.
    panel_front: Option<isize>,
    /// The panel holds Escape while it's open.
    escape_held: bool,
    /// Text pasted into the password box, read off this thread.
    pasted: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    /// What the dial is driving, while it isn't the engine's.
    nav: Option<Goal>,
    dock: dock::Dock,
    dock_place_now: Place,
    body_window: Surface,
    scene: scene::Scene,
    /// The cover's colour, for a theme that follows it, and the theme as drawn.
    cover: Option<u32>,
    painted: Looks,
    /// The same as the docks draw it: their own shape, glass and border.
    dock_painted: Arc<nightsky_theme::Theme>,
    place: Place,
    hidden_at: Instant,
    last: Instant,
    /// Animation frames: one per refresh at most (presenting does not wait for
    /// the screen), and new content waits for the next frame, not longer.
    pacer: Pacer,
    next_frame: Instant,
    pending: bool,
    sampler: Option<LoadSampler>,
    weather_at: Option<Instant>,
    outside_since: Option<Instant>,
    /// The pointer left a state that had opened up, or the line at the top edge.
    shrink_since: Option<Instant>,
    peek_since: Option<Instant>,
    /// The pointer reached the top edge: the dashboard opens only if it rests there.
    hover_since: Option<Instant>,
    /// Wheel input not yet turned into a pane change, and when the last change was.
    wheel: i32,
    wheel_at: Instant,
    scrolled_at: Instant,
    /// Opened by a command rather than the pointer: stays up until then.
    pinned_until: Option<Instant>,
    /// When to bring up again what went away: something was lost, or failed.
    reopen_at: Option<Instant>,
    /// How many times in a row there was no time to wait.
    hurried: u32,
    /// The last time graphics were lost.
    lost_at: Option<Instant>,
    /// Project Night Sky's own Start.
    start: super::start::Start,
    /// The wallpaper picker.
    wallpick: super::wallpick::view::WallPick,
    menu: super::menu::view::Menu,
    board: super::board::view::Board,
    /// A sign-in code is on show: nothing that shows it is shared.
    secret: bool,
    /// One look turning into another.
    morph: Option<super::morph::Morph>,
    /// Where the pointer was as the switcher came up: it marks nothing
    /// until it moves from there.
    switch_rest: Option<Option<(i32, i32)>>,
    /// The audio spectrum, only while music shows.
    spectrum: Option<super::spectrum::Spectrum>,
    spectrum_since: Instant,
    /// Kept for the thread's life: Windows' compositor runs on it.
    _queue: Option<windows::System::DispatcherQueueController>,
}

impl Overlay {
    fn new(rx: Receiver<Show>, island: Island, options: Options) -> Option<Self> {
        let Ok(hwnd) = window(w!("NightSky-island"), Some(proc), true) else {
            crate::log::warn("island window unavailable");
            return None;
        };
        island.hwnd.store(hwnd.0 as isize, std::sync::atomic::Ordering::Release);
        let queue = gfx::dispatcher_queue();
        let strip = window(w!("NightSky-island-hover"), Some(strip_proc), false).ok();
        // Files dropped on the island are held on its shelf.
        let shelf = super::shelf::FileShelf::load(&crate::paths::shelf_file());
        let shelf_taken = options.shelf && strip.is_some_and(take_shelf_drops);
        // The wheel's own window, in the middle of the screen.
        let stage = window(w!("NightSky-wheel"), Some(stage_proc), true).ok();
        let previews = window(w!("NightSky-previews"), Some(switch_proc), true).ok();
        let stage_window = Surface::new("wheel", stage).under(previews).on(Device::Motion);
        // The stack of live windows uses that clear window too, on the graphics card.
        let stack_window = Surface::new("stack", previews).on(Device::Card);
        let dock_window = Surface::new("dock", input_window(w!("NightSky-dock"), Some(dock_proc)).map_err(|e| crate::log::warn(format!("dock window unavailable: {e}"))).ok());
        // Files dragged onto the dock, as onto the taskbar.
        if let Some(hwnd) = dock_window.hwnd {
            if !nightsky_win::drop::accept(hwnd, |d| DRAGS.with(|q| q.borrow_mut().push(d))) {
                crate::log::warn("the dock can't take dropped files");
            }
        }
        let panel_window = Surface::new("panel", input_window(w!("NightSky-panel"), Some(panel_proc)).map_err(|e| crate::log::warn(format!("panel window unavailable: {e}"))).ok());
        let mut panel = panel::Panel::new();
        panel.aims = options.panels.clone();
        let start_aim = options.start_aim;
        art::set_dock_icon(options.dock.largest_icon());
        let mut dock = dock::Dock::new();
        dock.set_look(&options.dock);
        let dock_place_now = dock_place(options.ui);
        let body_window = Surface::new("island", Some(hwnd));
        let mut scene = scene::Scene::new();
        scene.set_calm(options.calm);
        scene.set_switch_look(options.switcher);
        scene.set_form(options.looks.of(Part::Island));
        scene.set_apart(options.looks.of(Part::Wheel), options.looks.of(Part::Switcher));
        scene.set_ui(options.ui);
        scene.set_lyrics_offset(options.lyrics_offset);
        scene.set_shelf(shelf.files.clone());
        scene.set_monitor(options.monitor);
        scene.set_idle_hide(options.idle_hide);
        scene.set_loader(art::start(island.clone()));
        let painted = options.looks.clone();
        let painted_start = painted.of(Part::Start).clone();
        let wallpick = super::wallpick::view::WallPick::new(island.clone(), painted.all().clone());
        let menu_to = island.clone();
        let menu = super::menu::view::Menu::new(move |said| menu_to.menu_said(said), painted.of(Part::Menu).clone());
        let board_to = island.clone();
        let board = super::board::view::Board::new(move |said| board_to.board_said(said), painted.all().clone());
        let place = placement(&options, scene.docked());
        let (hidden_at, last) = (Instant::now(), Instant::now());
        let pacer = Pacer::new();
        Some(Self {
            rx,
            island,
            options,
            strip,
            strip_at: None,
            shelf,
            shelf_taken,
            covered: false,
            previews,
            over_key: None,
            over_up: false,
            over_named: String::new(),
            stage_window,
            stage_at: (0, 0),
            stage_hidden_at: Instant::now(),
            stack_window,
            stack_rested: None,
            stack_hidden_at: Instant::now(),
            dock_window,
            panel_window,
            panel,
            panel_key: None,
            panel_typing: None,
            panel_at: None,
            tray_hover: None,
            drag_over: None,
            others: Vec::new(),
            panel_screen: None,
            front_seen: (0, false),
            buttons_down: false,
            panel_front: None,
            escape_held: false,
            pasted: std::sync::Arc::new(std::sync::Mutex::new(None)),
            nav: None,
            dock,
            dock_place_now,
            body_window,
            scene,
            cover: None,
            dock_painted: Arc::new(painted.of(Part::Dock).for_dock()),
            painted,
            place,
            hidden_at,
            last,
            pacer,
            next_frame: Instant::now(),
            pending: false,
            sampler: None,
            weather_at: None,
            outside_since: None,
            shrink_since: None,
            peek_since: None,
            hover_since: None,
            wheel: 0,
            wheel_at: Instant::now(),
            scrolled_at: Instant::now(),
            pinned_until: None,
            reopen_at: None,
            hurried: 0,
            lost_at: None,
            wallpick,
            menu,
            board,
            secret: false,
            morph: None,
            start: {
                // Ready for its first open a little after the daemon starts, before anyone asks.
                let mut start = super::start::Start::new(painted_start);
                start.set_aim(start_aim);
                start.prepare_after(super::start::PREPARE_AFTER);
                start
            },
            switch_rest: None,
            spectrum: None,
            spectrum_since: Instant::now(),
            _queue: queue,
        })
    }

    /// One turn of the loop; false when the thread is told to end.
    fn turn(&mut self) -> bool {
        self.place_strip();
        self.sleep();
        if !self.pump() {
            return false;
        }
        let now = Instant::now();
        let (mut fresh, open_asked) = self.take_shows(now);
        fresh |= self.shelf_turn(now);
        fresh |= self.pointer(now, open_asked);
        // What the dial was driving went: it hears nothing more, so it lets go.
        if (self.nav == Some(Goal::Dashboard) && !self.scene.dashboard_open()) || (self.nav == Some(Goal::Dock) && !self.dock.on) || (self.nav == Some(Goal::Start) && !self.start.is_open()) || (self.nav == Some(Goal::Wall) && !self.wallpick.is_open()) || (self.nav == Some(Goal::Menu) && !self.menu.is_open()) || (self.nav == Some(Goal::Board) && !self.board.is_open()) {
            self.nav_leave(true);
        }
        if self.reopen_at.is_some_and(|at| now >= at) {
            self.reopen_at = None;
            fresh = true;
        }
        self.scene.expire(now);
        fresh |= self.scene.tick(now);
        self.follow_spectrum(now);
        self.follow_sampler();
        self.dock_turn();
        self.publish_icons();
        self.publish_bars();
        self.panel_turn();
        self.start_turn(now);
        self.wallpick_turn(now);
        {
            let _felt = self.felt(Part::Menu);
            self.menu.turn(now);
        }
        {
            let _felt = super::motion::felt(self.painted.all().motion);
            self.board.turn(now);
        }
        self.morph_turn(now);
        self.leave_full_screen();
        self.show_body(now, fresh);
        self.show_stage(now, fresh);
        self.stage_window.take_pointer(self.scene.wheel_pointer());
        self.show_stack(now);
        self.switch_turn();
        // A wheel that was cut off has nothing moving, so without this no frame
        // would ever come to find it gone.
        self.pending |= fresh || (self.stage_window.shown && self.scene.wheel_gone());
        // What's new doesn't wait out a slow frame.
        if fresh {
            self.next_frame = self.next_frame.min(now);
        }
        self.frame(now);
        self.secret_gone();
        true
    }

    /// A sign-in code has gone: back into screen sharing, if that's the
    /// setting, once the screen has a frame without it.
    fn secret_gone(&mut self) {
        if !self.secret || self.scene.has_secret() || self.scene.animating() {
            return;
        }
        if self.body_window.shown {
            // Its last frame may be the one with the code.
            if self.pending {
                return;
            }
            // SAFETY: waits for Windows to have that frame up.
            let _ = unsafe { windows::Win32::Graphics::Dwm::DwmFlush() };
        } else {
            // Put away with its last frame, which would come up with it.
            self.body_window.release();
        }
        self.secret = false;
        self.keep_private();
    }

    /// The spectrum runs while music that plays is on show, and stops as
    /// soon as it isn't; what it cost is logged as it stops.
    fn follow_spectrum(&mut self, now: Instant) {
        let want = self.options.spectrum && self.body_window.shown && self.scene.wants_spectrum();
        if want != self.spectrum.is_some() {
            if let Some(gone) = self.spectrum.take() {
                let ran = now.saturating_duration_since(self.spectrum_since).as_secs_f64();
                let busy = gone.busy_ns.load(std::sync::atomic::Ordering::Acquire) as f64 / 1e6;
                crate::log::info(format!("spectrum: ran {ran:.1} s, its thread {busy:.1} ms of processor time ({:.2}%)", busy / 10.0 / ran.max(0.001)));
                self.scene.set_spectrum(None);
            } else {
                self.spectrum = Some(super::spectrum::Spectrum::start());
                self.spectrum_since = now;
            }
        }
        if let Some(s) = &self.spectrum {
            self.scene.set_spectrum(Some(s.levels()));
        }
    }

    /// The system is read once a second while the dashboard is open or the
    /// hardware monitor shows, and not at all otherwise.
    fn follow_sampler(&mut self) {
        let want = self.scene.dashboard_open() || (self.body_window.shown && self.scene.monitor_showing());
        if want && self.sampler.is_none() {
            self.sampler = Some(LoadSampler::start(self.island.clone()));
        } else if !want && self.sampler.is_some() {
            self.sampler = None;
        }
    }

    /// Files dragged over the island or dropped there, and files dragged off
    /// its shelf; true when that changed what's on show.
    fn shelf_turn(&mut self, now: Instant) -> bool {
        use nightsky_win::drop::Dragging;
        let mut fresh = false;
        for drag in ISLAND_DRAGS.with(|q| std::mem::take(&mut *q.borrow_mut())) {
            if !self.shelf_taken {
                continue;
            }
            match drag {
                Dragging::Over(..) => fresh |= self.scene.set_shelf_over(true),
                Dragging::Left => fresh |= self.scene.set_shelf_over(false),
                Dragging::Dropped(_, _, files) => {
                    self.scene.set_shelf_over(false);
                    if !files.is_empty() {
                        self.shelf.add(&files);
                        self.scene.set_shelf(self.shelf.files.clone());
                        self.scene.shelf_dropped(now);
                        crate::log::info(format!("shelf: holds {} files", self.shelf.files.len()));
                    }
                    fresh = true;
                }
            }
        }
        // Pressed on the shelf's pane and moved: what was under the press is
        // dragged out, as from Explorer.
        if let Some(down) = STRIP_DOWN.with(|d| d.get()) {
            if !buttons().0 {
                STRIP_DOWN.with(|d| d.set(None));
            } else if let Some(p) = cursor().filter(|p| (p.0 - down.0).abs() + (p.1 - down.1).abs() > 6) {
                let _ = p;
                STRIP_DOWN.with(|d| d.set(None));
                let (x, y) = to_canvas(&self.place, down);
                let files = self.scene.shelf_hit(x, y).map(|hit| self.scene.shelf_files(hit)).unwrap_or_default();
                if !files.is_empty() {
                    let dropped = nightsky_win::drag_out::files(&files);
                    crate::log::info(format!("shelf: {} dragged out, {}", files.len(), if dropped { "dropped" } else { "not dropped" }));
                    // Let go at the end of the drag: that's no click on the island.
                    CLICK.with(|c| c.set(None));
                    self.pinned_until = Some(Instant::now() + Duration::from_millis(GRACE_MS));
                    fresh = true;
                }
            }
        }
        fresh
    }

    /// The shelf turned on or off in settings: the strip takes drops, or not.
    fn follow_shelf_option(&mut self) {
        let Some(strip) = self.strip else { return };
        if self.options.shelf && !self.shelf_taken {
            self.shelf_taken = take_shelf_drops(strip);
        } else if !self.options.shelf && self.shelf_taken {
            nightsky_win::drop::refuse(strip);
            self.shelf_taken = false;
            self.scene.set_shelf_over(false);
        }
    }

    fn place_strip(&mut self) {
        // The hover strip follows the screen the user works on (hidden when
        // the dashboard is off) and covers the dashboard while it is open.
        if let Some(strip) = self.strip {
            // It stepped aside for a click: it stays away until the button is up
            // and a double-click has had its time, then comes back.
            if let Some(at) = PASSED.with(|p| p.get()) {
                // SAFETY: a plain query.
                let wait = Duration::from_millis(unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() } as u64);
                if buttons().0 || at.elapsed() < wait {
                    return;
                }
                PASSED.with(|p| p.set(None));
                self.strip_at = None;
            }
            let want = if self.body_window.shown && (self.scene.dashboard_open() || self.scene.has_state() || self.scene.shelf_showing()) {
                let (w, h) = self.scene.target_outline();
                let left = self.place.x + ((CANVAS_W - w) / 2.0 * self.place.scale) as i32;
                let bottom = self.place.y + ((scene::TOP_MARGIN + h) * self.place.scale) as i32;
                Some((left, self.place.top, ((w + self.scene.bubble_room()) * self.place.scale) as i32, bottom - self.place.top))
            } else if !self.options.dashboard || self.covered {
                // Anything over a full-screen window, however thin or clear, makes
                // Windows compose it instead of showing it directly, which costs
                // it latency and any tear-free flipping it had.
                None
            } else {
                let p = placement(&self.options, self.scene.docked());
                let width = (220.0 * p.scale) as i32;
                Some((p.centre - width / 2, p.top, width, 2))
            };
            if want != self.strip_at {
                match want {
                    Some((x, y, w, h)) => show_window(strip, x, y, w, h),
                    None => hide_window(strip),
                }
                self.strip_at = want;
            }
        }
    }

    /// Waits for the next thing to do.
    fn sleep(&mut self) {
        // Sleep until a message and the next frame; or, with nothing moving, until
        // the next expiry or (dashboard open) the next look at the pointer.
        if ((self.body_window.shown || self.stage_window.shown) && (self.scene.animating() || self.pending)) || (self.dock_window.shown && self.dock.moving()) || self.others_moving() || self.panel.moving() || self.scene.stack.active() || self.stack_left_up() || self.scene.pictures_fading() || self.start.moving() || self.wallpick.moving() || self.menu.moving() || self.board.moving() {
            self.pacer.wait_until(self.next_frame);
        } else {
            let mut wait = self.scene.next_expiry().map_or(u32::MAX, |at| at.saturating_duration_since(Instant::now()).as_millis() as u32);
            if self.rests() {
                wait = wait.min(RELEASE_AFTER.saturating_sub(self.hidden_at.elapsed()).as_millis() as u32);
            }
            if let Some(at) = self.card_goes_at() {
                wait = wait.min(at.saturating_duration_since(Instant::now()).as_millis() as u32);
            }
            if let Some(at) = self.stage_goes_at() {
                wait = wait.min(at.saturating_duration_since(Instant::now()).as_millis() as u32);
            }
            if let Some(at) = self.reopen_at {
                wait = wait.min(at.saturating_duration_since(Instant::now()).as_millis() as u32);
            }
            if let Some(at) = self.start.wake_at() {
                wait = wait.min(at.saturating_duration_since(Instant::now()).as_millis() as u32);
            }
            if self.morph.is_some() {
                wait = wait.min(40);
            }
            if let Some(at) = self.board.wake_at() {
                wait = wait.min(at.saturating_duration_since(Instant::now()).as_millis() as u32);
            }
            if let Some(at) = self.menu.wake_at() {
                wait = wait.min(at.saturating_duration_since(Instant::now()).as_millis() as u32);
            }
            if let Some(at) = self.wallpick.wake_at() {
                wait = wait.min(at.saturating_duration_since(Instant::now()).as_millis() as u32);
            }
            if self.scene.dashboard_open() || self.scene.expanded() || self.scene.peeking() || self.scene.counting() {
                wait = wait.min(150);
            }
            if self.hover_since.is_some() {
                wait = wait.min(60);
            }
            if self.dock_window.shown {
                // The clock, a pointer resting on an app, an app's pulse.
                wait = wait.min(if self.dock.off_screen() { 0 } else { self.dock.rest_ms() });
            }
            if self.panel.is_open() {
                // A click anywhere else closes it.
                wait = wait.min(30);
            }
            // A time that stays in the past would keep a whole core busy: it
            // costs little this way, and is told of.
            self.hurried = if wait == 0 { self.hurried.saturating_add(1) } else { 0 };
            if self.hurried == HURRIED {
                crate::log::warn("the island's thread has had something overdue for a while, and now looks four times a second until it's over");
            }
            if self.hurried >= HURRIED {
                wait = HURRIED_WAIT_MS;
            }
            // SAFETY: waits on this thread's queue only.
            unsafe { MsgWaitForMultipleObjectsEx(None, wait.max(1), QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            self.last = Instant::now();
        }
    }

    /// Handles this thread's window messages; false when it's told to end.
    fn pump(&mut self) -> bool {
        let mut msg = MSG::default();
        // SAFETY: standard message pump for this thread.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return false;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        true
    }

    /// The screens changed: everything that's up moves to where it now belongs,
    /// at the size and scale it now has. Nothing else reads them once it's up.
    fn displays_changed(&mut self) {
        // Start closes: the next open measures the screens again.
        self.start.close_now(super::start::Leave::Back);
        self.menu.close_now();
        self.board.close_now();
        self.wallpick.close_now();
        self.wallpick_says();
        self.pacer = Pacer::new();
        self.strip_at = None;
        self.dock_place_now = dock_place(self.options.ui);
        let p = self.dock_place_now;
        let (panel_w, panel_h) = panel::Panel::canvas(p.scale);
        let dock_fits = !self.dock_window.shown || self.dock_window.resize(p.w, p.h, p.scale);
        let panel_fits = self.panel_window.gfx.is_none() || self.panel_window.resize(panel_w, panel_h, p.scale);
        self.place = placement(&self.options, self.scene.docked());
        let body = self.place;
        let body_fits = !self.body_window.shown || self.body_window.resize(body.w, body.h, body.scale);
        let screen = screen_place(self.options.ui);
        let whole = screen_place(1.0);
        let stage_fits = !self.stage_window.shown || self.stage_window.resize(screen.w, screen.h, screen.scale);
        let stack_fits = !self.stack_window.shown || self.stack_window.resize(whole.w, whole.h, whole.scale);
        if !(dock_fits && panel_fits && body_fits && stage_fits && stack_fits) {
            self.lost("new display size");
            return;
        }
        if self.dock_window.shown {
            self.dock_window.show_at(p.x, p.y, p.w as i32, p.h as i32);
            nightsky_win::tray::set_bounds(p.x, p.y, p.w as i32, p.h as i32);
        }
        // The other screens' docks come up again where their screens now are.
        for other in &mut self.others {
            other.window.hide();
            other.window.shown = false;
            other.window.release();
        }
        if self.body_window.shown {
            self.body_window.show_at(body.x, body.y, body.w as i32, body.h as i32);
        }
        if self.stage_window.shown {
            self.stage_window.show_at(screen.x, screen.y, screen.w as i32, screen.h as i32);
        }
        if self.stack_window.shown {
            self.stack_window.show_at(whole.x, whole.y, whole.w as i32, whole.h as i32);
            self.scene.stack.borrow_mut().resized();
        }
        self.stage_at = (screen.x, screen.y);
        self.scene.icons_resized();
        // Regions and panel positions were worked out for the old screens.
        self.dock_window.area = None;
        self.panel_window.area = None;
        self.panel_at = None;
        self.dock.repaint();
        self.panel.repaint();
    }

    /// What the dial asked for while it drives the overlays; true when that
    /// changed what's on screen.
    fn nav(&mut self, nav: Nav, now: Instant) -> bool {
        match (nav, self.nav) {
            (Nav::Enter(goal), _) => self.nav_enter(goal, now),
            (Nav::Leave, _) => self.nav_leave(false),
            (step, Some(Goal::Dashboard)) => return self.nav_dashboard(step, now),
            (step, Some(Goal::Dock)) => self.nav_bar(step, now),
            (step, Some(Goal::Start)) => {
                self.start.nav(step);
                self.start_says();
            }
            (step, Some(Goal::Wall)) => {
                self.wallpick.nav(step);
                self.wallpick_says();
            }
            (step, Some(Goal::Menu)) => self.menu.nav(step),
            (step, Some(Goal::Board)) => self.board.nav(step),
            (_, None) => {}
        }
        false
    }

    fn nav_enter(&mut self, goal: Goal, now: Instant) {
        if self.nav.is_some_and(|on| on != goal) {
            self.nav_leave(false);
        }
        match goal {
            Goal::Dock if !self.dock.on => {
                self.island.dock(dock::DockCommand::NavLeft);
                return;
            }
            // Start didn't open (over a full-screen game): the dial goes straight back.
            Goal::Start if !self.start.is_open() => {
                self.island.dock(dock::DockCommand::NavLeft);
                return;
            }
            Goal::Wall if !self.wallpick.is_open() => {
                self.island.dock(dock::DockCommand::NavLeft);
                return;
            }
            Goal::Board if !self.board.is_open() => {
                self.island.dock(dock::DockCommand::NavLeft);
                return;
            }
            Goal::Menu if !self.menu.is_open() => {
                self.island.dock(dock::DockCommand::NavLeft);
                return;
            }
            Goal::Dock => self.dock.nav_start(),
            Goal::Dashboard => self.pinned_until = Some(now + NAV_KEEP),
            Goal::Start | Goal::Wall | Goal::Menu | Goal::Board => {}
        }
        self.nav = Some(goal);
    }

    /// The dial goes back to the engine and what it had open goes. `tell`: the
    /// app doesn't know yet.
    fn nav_leave(&mut self, tell: bool) {
        match self.nav.take() {
            Some(Goal::Dock) => {
                self.panel.close();
                self.dock.nav_stop();
            }
            Some(Goal::Dashboard) => {
                self.pinned_until = None;
                self.scene.close_dashboard();
                self.sampler = None;
                self.pending = true;
            }
            // Start stays: the keys and the pointer still drive it.
            Some(Goal::Start | Goal::Wall) => {}
            Some(Goal::Menu) => self.menu.show(super::menu::MenuShow::Close, self.options.private),
            Some(Goal::Board) => self.board.show(super::board::BoardShow::Close, self.options.private || self.secret),
            None => return,
        }
        if tell {
            self.island.dock(dock::DockCommand::NavLeft);
        }
    }

    /// The pointer took over: the dial lets go and leaves everything where it is.
    fn nav_quiet(&mut self) {
        if self.nav.take().is_some() {
            self.pinned_until = None;
            self.dock.nav_stop();
            self.panel.nav_stop();
            self.island.dock(dock::DockCommand::NavLeft);
        }
    }

    /// The knob on the dashboard: it goes through the panes, and a click plays or pauses.
    fn nav_dashboard(&mut self, step: Nav, now: Instant) -> bool {
        self.pinned_until = Some(now + NAV_KEEP);
        match step {
            Nav::Turn(right) => self.scene.scroll(if right { 1 } else { -1 }),
            Nav::Click => match self.scene.nav_click(now) {
                Some(command) => {
                    self.island.media(command);
                    true
                }
                None => false,
            },
            Nav::Back => {
                self.nav_leave(true);
                true
            }
            _ => false,
        }
    }

    /// The dial on the dock, or on the panel open over it.
    fn nav_bar(&mut self, step: Nav, now: Instant) {
        let p = self.dock_place_now;
        let vw = p.w as f32 / p.scale;
        if self.panel.is_open() {
            let seen = panel::Seen { status: &self.dock.status, tray: &self.dock.tray, item: self.panel_key.as_deref().and_then(|k| match self.panel_screen.and_then(|s| self.others.iter().find(|o| o.screen == s)) { Some(o) => o.dock.item(k), None => self.dock.item(k) }) };
            let command = match step {
                Nav::Turn(right) => self.panel.nav_turn(right, &seen, now),
                Nav::Click => self.panel.nav_click(),
                Nav::Back => self.panel.nav_back(),
                Nav::Menu => self.panel.nav_menu(),
                _ => None,
            };
            if let Some(command) = command {
                self.island.dock(command);
            }
            // Something was chosen and that's the end of it. Back only goes to the bar.
            if matches!(step, Nav::Click | Nav::Menu) && !self.panel.is_open() {
                self.nav_leave(true);
            }
            return;
        }
        match step {
            Nav::Turn(right) => self.dock.nav_turn(right, vw),
            Nav::Click => match self.dock.nav_click(vw) {
                Some(dock::Press::Panel(kind, at)) => {
                    self.open_panel(kind, at, None);
                    self.panel.nav_start();
                }
                Some(dock::Press::Command(command)) => {
                    // Start, pressed with the dial: the app hands the dial on to it.
                    let to_start = matches!(command, dock::DockCommand::Start { dial: true, .. });
                    self.island.dock(command);
                    self.nav_leave(!to_start);
                }
                None => {}
            },
            Nav::Menu => match self.dock.nav_menu(vw) {
                Some(dock::Press::Panel(kind, at)) => {
                    self.open_panel(kind, at, None);
                    self.panel.nav_start();
                }
                Some(dock::Press::Command(command)) => {
                    self.island.dock(command);
                    self.nav_leave(true);
                }
                None => {}
            },
            Nav::Back => self.nav_leave(true),
            _ => {}
        }
    }

    /// What a click on the island or its bubble does, for the dial: with no
    /// pointer there to hold them up, they stay for a while by themselves. With
    /// nothing on the island, the line the pointer would bring comes first.
    fn open_up(&mut self, swap: bool, now: Instant) -> bool {
        if crate::fullscreen::busy() {
            return false;
        }
        if !swap && self.scene.expanded() {
            self.pinned_until = None;
            self.scene.set_expanded(false);
            return true;
        }
        if !self.scene.has_state() && !self.scene.dashboard_open() {
            self.scene.set_peek(true);
        }
        if swap {
            self.scene.swap();
        } else {
            self.scene.set_expanded(true);
        }
        self.pinned_until = Some(now + HELD_OPEN);
        self.shrink_since = None;
        self.peek_since = None;
        true
    }

    /// Opens a panel from the bar, with the readings it wants.
    /// Opens a panel above a dock: the main one, or another screen's. A press
    /// on the one it's open from puts it away again.
    fn open_panel(&mut self, kind: panel::PanelKind, at: f32, screen: Option<isize>) {
        let _felt = self.felt(Part::Dock);
        if matches!(kind, panel::PanelKind::Power | panel::PanelKind::Quick) {
            self.island.dock(dock::DockCommand::WantBrightness);
        }
        if matches!(kind, panel::PanelKind::Links | panel::PanelKind::Sound | panel::PanelKind::Power | panel::PanelKind::Calendar | panel::PanelKind::Quick) {
            self.island.dock(dock::DockCommand::Refresh(kind == panel::PanelKind::Links));
        }
        self.panel_key = match &kind {
            panel::PanelKind::App(key) | panel::PanelKind::Preview(key) => Some(key.clone()),
            _ => None,
        };
        if let panel::PanelKind::App(key) = &kind {
            self.island.dock(dock::DockCommand::WantRecent(key.clone()));
        }
        if self.move_panel_to(screen) {
            self.panel.open_it(kind, at);
        } else {
            self.panel.toggle(kind, at);
        }
    }

    /// The panel goes over to another dock's screen: its window comes up again
    /// there, at that screen's scale. Whether it moved.
    fn move_panel_to(&mut self, screen: Option<isize>) -> bool {
        if self.panel_screen == screen {
            return false;
        }
        self.panel_screen = screen;
        if self.panel_window.shown {
            self.panel_window.hide();
            self.panel_window.shown = false;
            self.panel_window.release();
            self.panel_at = None;
        }
        self.panel.kind.is_some()
    }

    /// Everything the loop keeps going for the pointer stops.
    fn hush(&mut self) {
        // The app may not be who asked: turning the island off comes this way.
        if self.nav.take().is_some() {
            self.island.dock(dock::DockCommand::NavLeft);
        }
        self.dock.nav_stop();
        self.menu.show(super::menu::MenuShow::Close, self.options.private);
        self.board.show(super::board::BoardShow::Close, self.options.private || self.secret);
        self.panel.close();
        self.sampler = None;
        self.pinned_until = None;
        self.hover_since = None;
        self.outside_since = None;
        self.peek_since = None;
        self.shrink_since = None;
    }

    /// Takes what's been asked for: whether it changed what's on screen, and whether the dashboard was asked to open.
    fn take_shows(&mut self, now: Instant) -> (bool, bool) {
        let mut fresh = false;
        let mut open_asked = false;
        while let Ok(show) = self.rx.try_recv() {
            if let Show::Nav(nav) = show {
                open_asked |= nav == Nav::Enter(Goal::Dashboard);
                fresh |= self.nav(nav, now);
                continue;
            }
            if matches!(show, Show::Expand | Show::Swap) {
                fresh |= self.open_up(show == Show::Swap, now);
                continue;
            }
            if let Show::Dashboard { open, scroll } = show {
                match open {
                    Some(true) => {
                        open_asked = true;
                        self.pinned_until = Some(now + HELD_OPEN);
                    }
                    Some(false) => {
                        self.pinned_until = None;
                        self.scene.close_dashboard();
                        self.sampler = None;
                        fresh = true;
                    }
                    None => {}
                }
                fresh |= self.scene.scroll(scroll);
                continue;
            }
            if matches!(show, Show::Quiet) {
                self.hush();
                fresh |= self.scene.apply(show, now);
                continue;
            }
            if let Show::Covered(on) = show {
                self.covered = on;
                // Nothing over a full-screen window, not even the dots: it
                // comes back once the window isn't full screen. What needs you
                // may stay, if you asked for that.
                if on && self.body_window.shown && self.kept_off() {
                    self.body_window.hide();
                    self.body_window.shown = false;
                } else if !on {
                    fresh = true;
                }
                continue;
            }
            if let Show::LookTurns { to, after, ms } = show {
                // What's playing lights the accent as before, when it does.
                self.options.looks = *to;
                let look = self.look_now();
                self.turn_into(look, ms, now + Duration::from_millis(u64::from(after)));
                continue;
            }
            if let Show::Activities(list) = &show
                && !self.secret
                && list.iter().any(|a| a.id == super::SECRET)
            {
                // Before it's drawn, not after.
                self.secret = true;
                self.keep_private();
            }
            if let Show::Board(b) = show {
                let _felt = super::motion::felt(self.painted.all().motion);
                self.board.show(b, self.options.private || self.secret);
                continue;
            }
            if let Show::Menu(m) = show {
                let _felt = self.felt(Part::Menu);
                self.menu.show(m, self.options.private);
                continue;
            }
            if let Show::Shelve(files) = show {
                if self.options.shelf {
                    self.shelf.add(&files);
                    self.scene.set_shelf(self.shelf.files.clone());
                    self.scene.shelf_dropped(now);
                    fresh = true;
                }
                continue;
            }
            if let Show::WallPick(w) = show {
                let _felt = super::motion::felt(self.painted.all().motion);
                if matches!(w, super::wallpick::WallShow::Open(_)) {
                    let above = [&self.dock_window, &self.body_window, &self.stage_window, &self.panel_window, &self.stack_window].into_iter().map(|s| s.hwnd).chain(self.others.iter().map(|o| o.window.hwnd)).flatten().collect();
                    self.wallpick.set_above(above);
                }
                self.wallpick.show(w);
                self.wallpick_says();
                continue;
            }
            if let Show::Start(ask) = show {
                self.start_ask(ask);
                continue;
            }
            if let Show::StartData(data) = show {
                self.start.set_data(*data);
                self.start_weather(now);
                continue;
            }
            if let Show::StartResults { line, rows } = show {
                self.start.results(&line, rows);
                // The rows' app icons come from the dock's shelf, loaded once.
                for key in self.start.icons_wanted() {
                    self.scene.want_icon(&key);
                    if let Some(art) = self.scene.art_of(&key) {
                        self.start.icon(&key, Some(art));
                    }
                }
                continue;
            }
            // What plays and the weather go on to the island too.
            self.start.hear(&show);
            if matches!(show, Show::Displays) {
                self.displays_changed();
                fresh = true;
                continue;
            }
            // The show/hide key: what lasts on the island tucks away or comes
            // back; with nothing there, the time's line shows for a moment.
            if matches!(show, Show::Toggle) {
                if !self.scene.toggle_shown() {
                    if self.scene.dashboard_open() {
                        self.scene.close_dashboard();
                    } else if self.scene.peeking() {
                        self.scene.set_peek(false);
                    } else if !crate::fullscreen::busy() {
                        self.scene.set_peek(true);
                        self.peek_since = None;
                        self.pinned_until = Some(now + Duration::from_millis(TOGGLE_SHOWS_MS));
                    }
                }
                fresh = true;
                continue;
            }
            if let Show::Load(load) = show {
                self.scene.set_load(load);
                fresh |= self.scene.dashboard_open() || self.scene.monitor_showing();
                continue;
            }
            if matches!(show, Show::WeatherFailed) {
                // Not half an hour of nothing: the next look tries again.
                self.weather_at = now.checked_sub(WEATHER_EVERY - WEATHER_AGAIN);
            }
            if let Show::Dock(dock::DockShow::Screens(screens)) = show {
                self.sync_screens(screens);
                continue;
            }
            if let Show::Dock(dock::DockShow::Recent(key, files)) = show {
                self.panel.set_recent(key, files);
                continue;
            }
            if let Show::Dock(dock::DockShow::Open(kind)) = show {
                // Opened without the pointer (the dial, a key): over the middle of the dock.
                let p = self.dock_place_now;
                let at = p.w as f32 / p.scale / 2.0;
                // Asked to open, it opens: one already open stays (a click on the
                // dock is what toggles).
                if !(self.panel.is_open() && self.panel.kind.as_ref() == Some(&kind)) {
                    self.open_panel(kind, at, None);
                }
                self.panel.nav_start();
                continue;
            }
            if let Show::Dock(dock::DockShow::Toggle(kind)) = show {
                // A key (Win+N): as a click on its part, over it, which a
                // second press puts away; over the middle with no such part.
                let p = self.dock_place_now;
                let vw = p.w as f32 / p.scale;
                let at = match self.dock.press_for(&kind, vw) {
                    Some(dock::Press::Panel(_, at)) => at,
                    _ => vw / 2.0,
                };
                self.open_panel(kind, at, None);
                continue;
            }
            if let Show::Dock(hit @ (dock::DockShow::Hit(..) | dock::DockShow::Lift(..))) = show {
                // A window flew into its icon on this screen's dock, or is
                // flying in or out.
                let (dock::DockShow::Hit(_, screen) | dock::DockShow::Lift(screen, _)) = hit else { unreachable!() };
                match self.others.iter_mut().find(|o| o.screen == screen) {
                    Some(other) => {
                        other.dock.apply(hit);
                    }
                    None => {
                        self.dock.apply(hit);
                    }
                }
                continue;
            }
            if let Show::Dock(heard @ dock::DockShow::AppLevel(..)) = show {
                // On whichever bar the pointer is turning it.
                let bar = self.others.iter_mut().map(|o| &mut o.dock).find(|d| d.hovering()).unwrap_or(&mut self.dock);
                bar.apply(heard);
                continue;
            }
            if let Show::Dock(dock::DockShow::Check(open)) = show {
                if open {
                    self.panel.open_it(panel::PanelKind::NightSky, 1200.0);
                } else {
                    self.panel.close();
                }
                continue;
            }
            if let Show::Dock(show) = show {
                let _felt = self.felt(Part::Dock);
                // A game holds every screen.
                if matches!(show, dock::DockShow::Game(_)) {
                    for other in &mut self.others {
                        other.dock.apply(show.clone());
                    }
                }
                // Every screen's dock shows the wallpaper's small picture.
                if let dock::DockShow::Status(status) = &show {
                    for other in &mut self.others {
                        if other.dock.status.wall != status.wall {
                            other.dock.status.wall = status.wall.clone();
                            other.dock.repaint();
                        }
                    }
                }
                if self.dock.apply(show) {
                    self.panel.repaint();
                    for key in self.dock.wanted() {
                        self.scene.want_icon(&key);
                    }
                }
                continue;
            }
            if let Show::Switcher(s) = &show {
                fresh = true;
                if matches!(s, super::switcher::SwitchShow::Overview(_)) && !self.scene.switcher.over.listening() {
                    self.over_opens();
                }
            }
            let mut changed = false;
            if let Show::Media(media) = &show {
                let art = media.as_ref().and_then(|m| m.art.as_ref());
                let colour = art.and_then(|a| nightsky_theme::accent_of(&a.pixels, a.width, a.height));
                changed = colour != self.cover;
                self.cover = colour;
            }
            // An icon that came is drawn now, not whenever the bar next changes.
            if let Show::Art { key, art, shelf: super::Shelf::Icons } = &show {
                self.dock.repaint();
                self.panel.repaint();
                self.start.icon(key, art.clone());
            }
            let preferences = matches!(show, Show::Options(_));
            if let Show::Options(o) = &show {
                self.scene.set_idle_hide(o.idle_hide);
                if o.monitor != self.options.monitor {
                    fresh |= self.scene.set_monitor(o.monitor);
                }
                let resized = o.ui != self.options.ui || o.look != self.options.look || o.dock.tall() != self.options.dock.tall() || o.dock.largest_icon() != self.options.dock.largest_icon();
                let reglazed = o.glass != self.options.glass;
                let private = o.private != self.options.private;
                if !o.weather || o.weather_city != self.options.weather_city {
                    // Off, or somewhere else: what's known isn't to be shown.
                    self.scene.forget_weather();
                    self.weather_at = None;
                }
                self.options = o.clone();
                self.panel.aims = self.options.panels.clone();
                self.start.set_aim(self.options.start_aim);
                self.panel.repaint();
                if private {
                    self.keep_private();
                }
                self.scene.set_calm(self.options.calm);
                self.scene.set_switch_look(self.options.switcher);
                self.scene.set_form(self.options.looks.of(Part::Island));
                self.scene.set_apart(self.options.looks.of(Part::Wheel), self.options.looks.of(Part::Switcher));
                self.scene.set_ui(self.options.ui);
                self.scene.set_lyrics_offset(self.options.lyrics_offset);
                self.follow_shelf_option();
                self.dock.set_look(&self.options.dock);
                for other in &mut self.others {
                    other.dock.set_look(&self.options.dock);
                }
                // Icons drawn bigger than they were made are made again, bigger.
                if art::set_dock_icon(self.options.dock.largest_icon()) {
                    self.scene.icons_reloaded();
                    let keys: Vec<String> = self.dock.wanted().into_iter().chain(self.others.iter().flat_map(|o| o.dock.wanted())).collect();
                    for key in keys {
                        self.scene.want_icon(&key);
                    }
                }
                if resized {
                    self.displays_changed();
                }
                if reglazed {
                    self.rebuild();
                }
                if !self.options.dashboard {
                    self.scene.close_dashboard();
                }
                changed = true;
            }
            if changed {
                let look = self.look_now();
                self.turn_into(look, super::morph::THEME_MS, now);
            }
            if !preferences {
                fresh |= self.scene.apply(show, now);
            }
        }
        (fresh, open_asked)
    }

    /// Follows the pointer and clicks over the island; true when that changed what's on screen.
    fn pointer(&mut self, now: Instant, open_asked: bool) -> bool {
        let mut fresh = false;
        // Dashboard: opens when the pointer rests on the hover strip (a quick
        // flick to a browser tab does not open it), closes once it has left.
        if HOVERED.with(|h| h.replace(false)) && !self.scene.dashboard_open() && self.hover_since.is_none() {
            self.hover_since = Some(now);
        }
        let resting = match self.hover_since {
            Some(since) if pointer_on_strip(&placement(&self.options, self.scene.docked())) => since.elapsed() >= Duration::from_millis(DWELL_MS),
            Some(_) => {
                self.hover_since = None;
                false
            }
            None => false,
        };
        // The pointer at the top edge shows one line and nothing more: only a
        // click on the island opens it.
        let clicked = CLICK.with(|c| c.take());
        // A click on the bubble swaps the two activities and opens nothing.
        let swapped = clicked.is_some_and(|p| {
            let (x, y) = to_canvas(&self.place, p);
            !self.scene.dashboard_open() && self.scene.on_bubble(x, y)
        });
        if swapped {
            self.scene.swap();
            self.shrink_since = None;
            fresh = true;
        }
        let clicked = clicked.filter(|_| !swapped);
        let on_island = clicked.filter(|_| !self.scene.dashboard_open());
        if resting {
            self.hover_since = None;
            if !self.scene.dashboard_open() && !self.scene.has_state() && !crate::fullscreen::busy() {
                self.scene.set_peek(true);
                self.peek_since = None;
                fresh = true;
            }
        }
        // On an opened activity, its buttons take the click.
        let pressed = on_island.and_then(|p| {
            let (x, y) = to_canvas(&self.place, p);
            self.scene.activity_hit(x, y)
        });
        if let Some((id, at)) = pressed {
            self.island.dock(dock::DockCommand::Act(id, at));
            self.shrink_since = None;
        } else if on_island.is_some() && self.scene.has_state() && !self.scene.peeking() {
            self.shrink_since = None;
            self.scene.set_expanded(!self.scene.expanded());
            fresh = true;
        }
        let opening = open_asked || (on_island.is_some() && (self.scene.peeking() || self.scene.shelf_word()));
        if opening && !crate::fullscreen::busy() {
            // It opens on the screen you're on now, not where the island last was.
            let here = placement(&self.options, self.scene.docked());
            if self.body_window.shown && (here.x, here.y) != (self.place.x, self.place.y) {
                self.body_window.hide();
                self.body_window.shown = false;
            }
            self.hover_since = None;
            fresh |= self.scene.open_dashboard();
            self.island.media(MediaCommand::Refresh);
            self.outside_since = None;
            if self.sampler.is_none() {
                self.sampler = Some(LoadSampler::start(self.island.clone()));
            }
            if weather_due(self.options.weather, self.weather_at, now) {
                self.weather_at = Some(now);
                self.scene.weather_asked();
                fetch_weather(self.island.clone(), self.options.weather_city.clone());
            }
        }
        let turned = WHEEL.with(|w| w.replace(0));
        if self.scene.dashboard_open() {
            // The wheel moves one pane per notch; the rest of a fast spin or
            // a touchpad swipe is let go while the pane slides.
            if turned != 0 {
                if self.wheel_at.elapsed() > Duration::from_millis(400) {
                    self.wheel = 0;
                }
                self.wheel_at = now;
                self.wheel += turned;
                // A fast spin adds up while a pane slides, and takes as many
                // panes as it turned, rather than being dropped.
                if self.wheel.abs() >= 120 && self.scrolled_at.elapsed() >= Duration::from_millis(120) {
                    let steps = self.wheel / 120;
                    fresh |= self.scene.scroll(steps);
                    self.wheel -= steps * 120;
                    self.scrolled_at = now;
                }
            }
            let canvas = |p| to_canvas(&self.place, p);
            let clicked = clicked.filter(|_| on_island.is_none());
            if let Some(command) = clicked.and_then(|p| {
                let (x, y) = canvas(p);
                self.scene.hit(x, y)
            }) {
                self.scene.press(command, now);
                self.island.media(command);
                fresh = true;
            } else if let Some(hit) = clicked.and_then(|p| {
                let (x, y) = canvas(p);
                self.scene.shelf_hit(x, y)
            }) {
                // On the shelf: a file opens; Clear lets go of them all (the
                // files themselves stay where they are).
                match hit {
                    super::scene::ShelfHit::File(i) => {
                        // One that's gone since it was dropped drops off the shelf.
                        match self.shelf.files.get(i).cloned() {
                            Some(path) if std::path::Path::new(&path).exists() => {
                                std::thread::spawn(move || nightsky_win::shell::open(&path));
                            }
                            Some(_) => {
                                self.shelf.remove(i);
                                self.scene.set_shelf(self.shelf.files.clone());
                            }
                            None => {}
                        }
                    }
                    super::scene::ShelfHit::Clear => {
                        self.shelf.clear();
                        self.scene.set_shelf(Vec::new());
                        crate::log::info("shelf: cleared");
                    }
                    super::scene::ShelfHit::All => {}
                }
                fresh = true;
            }
            // A click on it that misses a button, or lands while a pane slides,
            // does nothing: the dashboard goes when the pointer leaves it.
            fresh |= self.scene.set_pointer(cursor().map(canvas));
            if pointer_inside(&self.place, &self.scene) || self.pinned_until.is_some_and(|t| now < t) {
                self.outside_since = None;
            } else if self.outside_since.get_or_insert(now).elapsed() > Duration::from_millis(GRACE_MS) {
                self.scene.close_dashboard();
                self.sampler = None;
                fresh = true;
            }
        }
        if self.scene.bubble_room() > 0.0 {
            fresh |= self.scene.set_bubble_pointer(cursor().map(|p| to_canvas(&self.place, p)));
        }
        // The rim lights under the pointer.
        fresh |= self.scene.set_hovered(pointer_inside(&self.place, &self.scene));
        // What a command opened stays for a while with no pointer there at all.
        let held = self.pinned_until.is_some_and(|t| now < t);
        if self.scene.peeking() {
            if pointer_inside(&self.place, &self.scene) || held {
                self.peek_since = None;
            } else if self.peek_since.get_or_insert(now).elapsed() > Duration::from_millis(GRACE_MS) {
                self.peek_since = None;
                self.scene.set_peek(false);
                fresh = true;
            }
        }
        if self.scene.expanded() {
            if pointer_inside(&self.place, &self.scene) || held {
                self.shrink_since = None;
            } else if self.shrink_since.get_or_insert(now).elapsed() > Duration::from_millis(GRACE_MS) {
                self.shrink_since = None;
                self.scene.set_expanded(false);
                fresh = true;
            }
        }
        fresh
    }

    /// The dock: on while it's wanted, and the pointer and clicks over it.
    fn dock_turn(&mut self) {
        let _felt = self.felt(Part::Dock);
        // Icons come in on the island's time, and these draw when they're told.
        if self.scene.icons_want_a_frame() {
            self.dock.repaint();
            self.panel.repaint();
            for other in &mut self.others {
                other.dock.repaint();
            }
        }
        // Project Night Sky's Start open on the main screen stands on this bar: it stays up, and Start lit.
        // As it opens, whatever the bar shows over it (a preview of an app's windows) goes.
        let ours = self.start.screen().is_some_and(|s| s == nightsky_win::window::main_screen());
        if self.dock.set_ours_open(ours) {
            self.panel.close();
        }
        // The Start plate's drive gear turns with Start's shaft, on the dock
        // Start stands on.
        if ours {
            self.dock.set_powered(self.start.powered_at());
            self.dock.set_shaft(self.start.shaft());
        }
        self.dock.set_life_on_battery(self.options.start_lively_on_battery);
        let wanted = self.dock.on && !self.dock.off_screen();
        if wanted && !self.dock_window.shown {
            if self.dock_window.hwnd.is_some() {
                self.dock_place_now = dock_place(self.options.ui);
                let p = self.dock_place_now;
                self.dock_window.open(p.w, p.h, p.scale, Some(&self.dock_painted));
                if self.dock_window.gfx.is_some() && !self.dock_window.resize(p.w, p.h, p.scale) {
                    self.lost("dock size");
                } else if self.dock_window.gfx.is_some() {
                    self.dock_window.show_at(p.x, p.y, p.w as i32, p.h as i32);
                    nightsky_win::tray::set_bounds(p.x, p.y, p.w as i32, p.h as i32);
                    self.dock_window.shown = true;
                    self.dock_window.area = None;
                    self.dock.repaint();
                } else {
                    self.reopen_when(self.dock_window.retry_at());
                }
            }
        } else if !wanted && self.dock_window.shown {
            self.dock_window.hide();
            self.dock_window.shown = false;
            self.dock_window.release();
            // It can't hear the pointer leave a window that's gone.
            DOCK_POINTER.with(|c| c.set(None));
        }
        if self.dock_window.shown {
            let p = self.dock_place_now;
            let dip = |at: (i32, i32)| (at.0 as f32 / p.scale, at.1 as f32 / p.scale);
            let (vw, vh) = (p.w as f32 / p.scale, p.h as f32 / p.scale);
            self.dock.set_held(DOCK_DOWN.with(|d| d.get()).map(dip), vw);
            // Only while the pointer is really over the bar's window: a leave
            // Windows never told would keep a part named and lit for good.
            // A drag, held down on the bar, carries on past its edge.
            let window = self.dock_window.hwnd.map(|h| h.0 as isize);
            let heard = DOCK_POINTER.with(|c| c.get());
            let pointer = if DOCK_DOWN.with(|d| d.get()).is_some() { heard } else { super::place::still_over(heard, super::place::window_under_pointer(), window) };
            DOCK_POINTER.with(|c| c.set(pointer));
            self.dock.set_pointer(pointer.map(dip), vw);
            // Resting on Start: the graphics card gets ready for it.
            if self.dock.on_start(vw) {
                self.start.warm();
            }
            // The part whose panel is open stays lit, and the bar stays up under it.
            let mine = self.panel_screen.is_none() && self.panel.is_open();
            self.dock.hush(mine);
            self.dock.set_open(if mine { self.panel.kind.as_ref() } else { None });
            let start = self.start_open();
            self.dock.set_start_open(start);
            // A file dragged over an app brings its window up after a moment;
            // dropped on it, the app opens it.
            for drag in DRAGS.with(|q| std::mem::take(&mut *q.borrow_mut())) {
                use nightsky_win::drop::Dragging;
                let dip = |x: i32, y: i32| ((x - p.x) as f32 / p.scale, (y - p.y) as f32 / p.scale);
                match drag {
                    Dragging::Over(x, y) => {
                        let at = dip(x, y);
                        self.dock.set_pointer(Some(at), vw);
                        let key = self.dock.app_at(vw, at.0);
                        match &mut self.drag_over {
                            Some((over, since, raised)) if Some(&*over) == key.as_ref() => {
                                if !*raised && since.elapsed() > Duration::from_millis(DRAG_RAISE_MS) {
                                    *raised = true;
                                    self.island.dock(dock::DockCommand::Raise(over.clone()));
                                }
                            }
                            _ => self.drag_over = key.map(|k| (k, Instant::now(), false)),
                        }
                    }
                    Dragging::Left => {
                        self.dock.set_pointer(None, vw);
                        self.drag_over = None;
                    }
                    Dragging::Dropped(x, y, files) => {
                        if let (Some(key), false) = (self.dock.app_at(vw, dip(x, y).0), files.is_empty()) {
                            self.island.dock(dock::DockCommand::OpenFiles(key, files));
                        }
                        self.dock.set_pointer(None, vw);
                        self.drag_over = None;
                    }
                }
            }
            if let Some((from, to)) = DOCK_DROP.with(|d| d.take()) {
                if let Some(command) = self.dock.moved(vw, from.0 as f32 / p.scale, to.0 as f32 / p.scale) {
                    self.island.dock(command);
                }
            }
            if let Some((x, y, button, mods)) = DOCK_CLICK.with(|c| c.take()) {
                self.nav_quiet();
                let point = (x as f32 / p.scale, y as f32 / p.scale);
                match self.dock.press_with(vw, vh, point, button, mods) {
                    Some(dock::Press::Command(command)) => {
                        self.panel.close();
                        self.island.dock(command);
                    }
                    Some(dock::Press::Panel(kind, at)) => self.open_panel(kind, at, None),
                    None => self.panel.close(),
                }
            }
            let wheel = DOCK_WHEEL.with(|w| w.replace(0));
            if wheel != 0 && self.dock.over_sound(vw) {
                // 2% a notch, as far as the wheel turned: a touchpad's small
                // steps add up to the same.
                const NOTCH: f32 = 120.0;
                let level = (self.dock.status.volume + wheel as f32 / NOTCH * 0.02).clamp(0.0, 1.0);
                self.dock.status.volume = level;
                self.dock.repaint();
                self.island.dock(dock::DockCommand::Volume(level));
            }
            // Over an app: its own volume.
            if let Some(command) = self.dock.wheel_app(vw, wheel) {
                self.island.dock(command);
            }
            // Over the wallpaper's part: the next one, or the one before.
            for command in self.dock.wheel_wallpaper(vw, wheel) {
                self.island.dock(command);
            }
            // Resting on an app shows its windows; leaving closes them.
            match (self.dock.rested(vw), &self.panel.kind) {
                (Some((key, at)), None) => {
                    self.panel_key = Some(key.clone());
                    self.move_panel_to(None);
                    self.panel.open_it(panel::PanelKind::Preview(key), at);
                }
                (Some((key, at)), Some(panel::PanelKind::Preview(open))) if *open != key || self.panel_screen.is_some() => {
                    self.panel_key = Some(key.clone());
                    self.move_panel_to(None);
                    self.panel.open_it(panel::PanelKind::Preview(key), at);
                }
                _ => {}
            }
            self.dock.tick();
        }
        self.others_turn();
    }

    /// The other screens' docks, as their screens now hold them.
    fn sync_screens(&mut self, screens: Vec<dock::ScreenDock>) {
        // A dock whose screen went, or whose screen keeps Windows' taskbar now.
        let gone: Vec<isize> = self.others.iter().map(|o| o.screen).filter(|s| !screens.iter().any(|d| d.screen == *s)).collect();
        if self.panel_screen.is_some_and(|s| gone.contains(&s)) {
            self.panel.close();
            self.panel_screen = None;
        }
        self.others.retain_mut(|o| {
            let stays = !gone.contains(&o.screen);
            if !stays {
                o.window.hide();
                o.window.release();
            }
            stays
        });
        for screen in screens {
            let at = match self.others.iter().position(|o| o.screen == screen.screen) {
                Some(at) => at,
                None => {
                    let window = Surface::new("dock", input_window(w!("NightSky-dock-other"), Some(other_dock_proc)).map_err(|e| crate::log::warn(format!("another screen's dock unavailable: {e}"))).ok());
                    let mut dock = Dock::new();
                    dock.set_slim();
                    dock.set_look(&self.options.dock);
                    self.others.push(OtherDock { screen: screen.screen, dock, window, place: screen_dock_place(screen.screen, self.options.ui) });
                    self.others.len() - 1
                }
            };
            let other = &mut self.others[at];
            other.dock.apply(dock::DockShow::Items(screen.items));
            other.dock.apply(dock::DockShow::Hidden(screen.cover));
            for key in other.dock.wanted() {
                self.scene.want_icon(&key);
            }
        }
    }

    fn others_moving(&self) -> bool {
        self.others.iter().any(|o| o.window.shown && o.dock.moving())
    }

    /// Each other screen's dock: on while wanted, and its pointer and clicks.
    fn others_turn(&mut self) {
        let _felt = self.felt(Part::Dock);
        let inputs = OTHER_INPUT.with(|q| std::mem::take(&mut *q.borrow_mut()));
        let mut asks: Vec<dock::DockCommand> = Vec::new();
        // (screen, panel, where, whether it's a preview from resting there)
        let mut opens: Vec<(isize, panel::PanelKind, f32, bool)> = Vec::new();
        let mut close = false;
        let mut lost = false;
        let panel_open = self.panel.kind.clone();
        let start_on = self.start.screen();
        let shaft = self.start.shaft();
        let powered = self.start.powered_at();
        let mut close_panel = false;
        for other in &mut self.others {
            // Start opening over this bar: whatever it shows over it goes.
            if other.dock.set_ours_open(start_on == Some(other.screen)) {
                close_panel = true;
            }
            // Its Start plate's drive gear turns with Start's shaft.
            if start_on == Some(other.screen) {
                other.dock.set_powered(powered);
                other.dock.set_shaft(shaft);
            }
            let wanted = other.dock.on && !other.dock.off_screen();
            if wanted && !other.window.shown && other.window.hwnd.is_some() {
                other.place = screen_dock_place(other.screen, self.options.ui);
                let p = other.place;
                other.window.open(p.w, p.h, p.scale, Some(&self.dock_painted));
                if other.window.gfx.is_some() && !other.window.resize(p.w, p.h, p.scale) {
                    lost = true;
                } else if other.window.gfx.is_some() {
                    other.window.show_at(p.x, p.y, p.w as i32, p.h as i32);
                    other.window.shown = true;
                    other.window.area = None;
                    other.dock.repaint();
                }
            } else if !wanted && other.window.shown {
                other.window.hide();
                other.window.shown = false;
                other.window.release();
            }
            if !other.window.shown {
                continue;
            }
            let p = other.place;
            let (vw, vh) = (p.w as f32 / p.scale, p.h as f32 / p.scale);
            let dip = |at: (i32, i32)| (at.0 as f32 / p.scale, at.1 as f32 / p.scale);
            let mine = other.window.hwnd.map(|h| h.0 as isize);
            for (hwnd, input) in inputs.iter().filter(|(h, _)| Some(*h) == mine) {
                let _ = hwnd;
                match *input {
                    OtherInput::Pointer(at) => other.dock.set_pointer(at.map(dip), vw),
                    OtherInput::Click(x, y, button, mods) => match other.dock.press_with(vw, vh, dip((x, y)), button, mods) {
                        // A click brings up its windows on this screen.
                        Some(dock::Press::Command(dock::DockCommand::Activate(key))) => {
                            close = true;
                            asks.push(dock::DockCommand::ActivateOn(key, other.screen));
                        }
                        // Start opens on this screen, out of this dock.
                        Some(dock::Press::Command(dock::DockCommand::Start { dial, .. })) => {
                            close = true;
                            asks.push(dock::DockCommand::Start { screen: Some(other.screen), dial });
                        }
                        Some(dock::Press::Command(command)) => {
                            close = true;
                            asks.push(command);
                        }
                        Some(dock::Press::Panel(kind, at)) => opens.push((other.screen, kind, at, false)),
                        None => close = true,
                    },
                    // Over an app or its wallpaper part, as on the main dock.
                    OtherInput::Wheel(delta) => {
                        asks.extend(other.dock.wheel_app(vw, delta));
                        asks.extend(other.dock.wheel_wallpaper(vw, delta));
                    }
                }
            }
            let mine_open = self.panel_screen == Some(other.screen) && panel_open.is_some();
            other.dock.hush(mine_open);
            other.dock.set_open(if mine_open { panel_open.as_ref() } else { None });
            // Resting on an app shows its windows on this screen, as on the main dock.
            if let Some((key, at)) = other.dock.rested(vw) {
                let preview = matches!(&panel_open, Some(panel::PanelKind::Preview(_)));
                let showing = mine_open && matches!(&panel_open, Some(panel::PanelKind::Preview(open)) if *open == key);
                if !showing && (panel_open.is_none() || preview) {
                    opens.push((other.screen, panel::PanelKind::Preview(key), at, true));
                }
            }
            other.dock.tick();
        }
        if lost {
            self.lost("another screen's dock size");
            return;
        }
        if close_panel || (close && opens.is_empty()) {
            self.panel.close();
        }
        for command in asks {
            self.island.dock(command);
        }
        for (screen, kind, at, rested) in opens {
            if rested {
                self.panel_key = match &kind {
                    panel::PanelKind::Preview(key) => Some(key.clone()),
                    _ => None,
                };
                self.move_panel_to(Some(screen));
                self.panel.open_it(kind, at);
            } else {
                self.open_panel(kind, at, Some(screen));
            }
        }
    }

    /// What Start was asked to do.
    fn start_ask(&mut self, show: super::StartShow) {
        let _felt = self.felt(Part::Start);
        use super::StartShow;
        let (screen, toggle) = match show {
            StartShow::Close => {
                self.start.close(super::start::Leave::Back);
                return;
            }
            StartShow::Done => {
                self.start.close(super::start::Leave::Away);
                return;
            }
            StartShow::Open { screen, .. } => (screen, false),
            StartShow::Toggle { screen, .. } => (screen, true),
        };
        self.answer_start(screen);
        if toggle && self.start.screen() == Some(screen) {
            self.start.close(super::start::Leave::Back);
            return;
        }
        let dock = self.start_dock(screen);
        let ask = super::start::Ask { theme: self.painted.of(Part::Start), calm: self.options.calm, ui: self.options.ui, dock, close_after: self.options.start_close_after, lively_on_battery: self.options.start_lively_on_battery };
        self.start.set_island(self.body_window.hwnd);
        self.start.open(screen, ask);
        self.start_weather(Instant::now());
    }

    /// Answer first: the Start button of the dock on `screen` shows its press
    /// on the very next frame, drawn and handed to the compositor now, before
    /// Start's open work. Waiting for that work (and, cold, for the first
    /// frames after it) made the press 20 to 150 ms late
    /// (`live_the_dock_answers_an_open_request_first`).
    fn answer_start(&mut self, screen: isize) {
        if screen == nightsky_win::window::main_screen() {
            self.dock.answer_start();
        } else if let Some(other) = self.others.iter_mut().find(|o| o.screen == screen) {
            other.dock.answer_start();
        } else {
            return;
        }
        self.draw_dock(0.0);
    }

    /// Start asks for the weather itself as it opens, when its section is on:
    /// the same fetch the dashboard makes (by IP unless a city is set), at
    /// most every half hour.
    fn start_weather(&mut self, now: Instant) {
        if self.start.is_open() && weather_due(self.options.weather && self.start.wants_weather(), self.weather_at, now) {
            self.weather_at = Some(now);
            fetch_weather(self.island.clone(), self.options.weather_city.clone());
        }
    }

    /// Where each dock's icons stand, for windows flying into them: only while
    /// a minimize effect wants them.
    fn publish_icons(&self) {
        use super::fly::docks;
        if !docks::wanted() {
            return;
        }
        let form = self.dock_painted.island_form;
        let mut all: Vec<(isize, docks::Placed)> = docks::dock_of(&self.dock, form, &self.dock_place_now).map(|d| (nightsky_win::window::main_screen(), d)).into_iter().collect();
        all.extend(self.others.iter().filter_map(|o| docks::dock_of(&o.dock, form, &o.place).map(|d| (o.screen, d))));
        docks::publish(all);
    }

    /// Where each dock's bar stands, for windows touching it ([dock] hide = "touches").
    fn publish_bars(&self) {
        let form = self.dock_painted.island_form;
        let mut all: Vec<(isize, dock::Pixels)> = self.dock.screen_bar(form, &self.dock_place_now).map(|r| (nightsky_win::window::main_screen(), r)).into_iter().collect();
        all.extend(self.others.iter().filter_map(|o| o.dock.screen_bar(form, &o.place).map(|r| (o.screen, r))));
        dock::publish_bars(all);
    }

    /// The dock Start stands on, on `screen`: the main dock on the main
    /// screen, another screen's slim dock, or none. In DIPs at that screen's
    /// scale, where it stands when it's up, even while it has slid away.
    fn start_dock(&self, screen: isize) -> Option<(super::start::place::Rect, Option<windows::Win32::Foundation::HWND>)> {
        let form = self.dock_painted.island_form;
        let bar = |dock: &Dock, p: &Place| start_dock_rect(dock, form, p);
        if screen == nightsky_win::window::main_screen() && self.dock.on {
            return Some((bar(&self.dock, &dock_place(self.options.ui)), self.dock_window.hwnd));
        }
        let other = self.others.iter().find(|o| o.screen == screen && o.dock.on)?;
        Some((bar(&other.dock, &screen_dock_place(other.screen, self.options.ui)), other.window.hwnd))
    }

    /// Start's turn: what its window heard, and its graphics kept only while wanted.
    fn start_turn(&mut self, now: Instant) {
        let _felt = self.felt(Part::Start);
        self.start.turn(now);
        // A little after the daemon starts, Start gets ready for its first open
        // on the main screen: a dial press then never takes the cold path.
        if self.start.prepare_due(now) {
            let primary = nightsky_win::window::main_screen();
            let dock = self.start_dock(primary);
            let ask = super::start::Ask { theme: self.painted.of(Part::Start), calm: self.options.calm, ui: self.options.ui, dock, close_after: self.options.start_close_after, lively_on_battery: self.options.start_lively_on_battery };
            self.start.prepare(primary, ask);
        }
        // Put away by a key, a click or being left alone: the dial goes now,
        // not when the loop next wakes.
        if self.nav == Some(Goal::Start) && !self.start.is_open() {
            self.nav_leave(true);
        }
        self.start_says();
    }

    /// The theme to draw in: as it came, with the accent of what's playing
    /// when it follows that.
    fn look_now(&self) -> Looks {
        self.options.looks.map(|theme| match self.cover {
            Some(c) if theme.accent_from == Some(nightsky_theme::AccentSource::Cover) => Arc::new(theme.with_accent(c)),
            _ => theme.clone(),
        })
    }

    /// `part` moves as its look does, for as long as this is kept.
    fn felt(&self, part: Part) -> super::motion::Felt {
        super::motion::felt(self.painted.of(part).motion)
    }

    /// Every part goes over to `look` from `now`, at once where nothing should move or
    /// nobody sees it.
    fn turn_into(&mut self, look: Looks, ms: u32, now: Instant) {
        if self.morph.as_ref().is_some_and(|m| *m.to() == look) {
            return;
        }
        if self.options.calm || self.covered || self.painted == look {
            self.morph = None;
            self.paint_theme(look);
        } else {
            self.morph = Some(super::morph::Morph::new(self.painted.clone(), look, ms, now));
            self.pending = true;
        }
    }

    /// Every part draws in its look. What stays as it is isn't drawn again.
    fn paint_theme(&mut self, look: Looks) {
        let dock = !Arc::ptr_eq(self.painted.of(Part::Dock), look.of(Part::Dock));
        self.painted = look;
        self.body_window.set_theme(self.painted.of(Part::Island));
        self.stack_window.set_theme(self.painted.of(Part::Switcher));
        self.paint_stage();
        if dock {
            self.panel_window.set_theme(self.painted.of(Part::Dock));
            self.dock_painted = Arc::new(self.painted.of(Part::Dock).for_dock());
            self.dock_window.set_theme(&self.dock_painted);
            for other in &mut self.others {
                other.window.set_theme(&self.dock_painted);
                other.dock.repaint();
            }
            self.dock.repaint();
            self.panel.repaint();
        }
        self.start.set_theme(self.painted.of(Part::Start), self.options.calm);
        self.wallpick.set_theme(self.painted.all());
        self.menu.set_theme(self.painted.of(Part::Menu));
        self.board.set_theme(self.painted.all());
        self.pending = true;
    }

    /// The wheel's window is Alt+Tab's too, each in its own look.
    fn paint_stage(&mut self) {
        let part = if self.scene.switcher.active() { Part::Switcher } else { Part::Wheel };
        self.stage_window.set_theme(self.painted.of(part));
    }

    /// A step of one look turning into another.
    fn morph_turn(&mut self, now: Instant) {
        let Some(m) = self.morph.as_mut() else { return };
        if let Some(look) = m.next(now) {
            self.paint_theme(look);
        }
        if self.morph.as_ref().is_some_and(|m| m.done()) {
            self.morph = None;
        }
    }

    fn wallpick_turn(&mut self, now: Instant) {
        let _felt = super::motion::felt(self.painted.all().motion);
        self.wallpick.turn(now);
        self.wallpick_says();
    }

    /// Sends on what the wallpaper picker said to the app.
    fn wallpick_says(&mut self) {
        for said in self.wallpick.said() {
            self.island.wall_said(said);
        }
    }

    /// Sends on what Start said: what's typed and chosen to the app, and a
    /// side item's command the way the island or a panel already sends it.
    fn start_says(&mut self) {
        use super::start::data::Sent;
        for said in self.start.said() {
            match said {
                Sent::Start(command) => self.island.start_said(command),
                Sent::Dock(command) => self.island.dock(command),
                Sent::Media(command) => self.island.media(command),
            }
        }
    }

    /// Whether a press is on one of the docks, the main one or another screen's.
    fn dock_under_press(&self) -> bool {
        let form = self.dock_painted.island_form;
        let main = self.dock_place_now;
        let bar = |dock: &Dock, p: &Place| on_screen(pixels(dock.area(form, p.w as f32 / p.scale, p.h as f32 / p.scale), p.scale), (p.x, p.y));
        (self.dock_window.shown && dock_pressed(bar(&self.dock, &main), self.dock_window.hwnd)) || self.others.iter().any(|o| o.window.shown && dock_pressed(bar(&o.dock, &o.place), o.window.hwnd))
    }

    /// Whether the pointer is on the dock the open panel came from.
    fn panel_dock_hovered(&self) -> bool {
        match self.panel_screen.and_then(|s| self.others.iter().find(|o| o.screen == s)) {
            Some(o) => o.dock.hovering(),
            None => self.dock.hovering(),
        }
    }

    /// Windows' Start menu or search is in front. Looked up only when the
    /// window in front changes.
    fn start_open(&mut self) -> bool {
        // SAFETY: a plain query.
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        if self.front_seen.0 != front {
            let exe = nightsky_win::focus::foreground().map(|(_, exe, _)| exe).unwrap_or_default();
            self.front_seen = (front, ["StartMenuExperienceHost.exe", "SearchHost.exe", "SearchApp.exe"].iter().any(|s| exe.eq_ignore_ascii_case(s)));
        }
        self.front_seen.1
    }

    /// Where the open panel's dock is: another screen's, or the main one.
    fn panel_place(&self) -> Place {
        self.panel_screen.and_then(|s| self.others.iter().find(|o| o.screen == s)).map_or(self.dock_place_now, |o| o.place)
    }

    /// The open panel: its window, its pointer, and a click outside closing it.
    fn panel_turn(&mut self) {
        let _felt = self.felt(Part::Dock);
        if self.panel.kind.is_some() {
            let p = self.panel_place();
            let screen_w = p.w as f32 / p.scale;
            self.panel.set_room(p.tall - dock::bar() - 22.0);
            if !self.panel_window.shown && self.panel_window.hwnd.is_some() {
                let (w, h) = panel::Panel::canvas(p.scale);
                self.panel_window.open(w, h, p.scale, Some(self.painted.of(Part::Dock)));
                self.panel_window.shown = self.panel_window.fit(w, h, p.scale);
                self.panel_window.area = None;
                self.panel_at = None;
                self.panel.repaint();
                if !self.panel_window.shown {
                    self.reopen_when(self.panel_window.retry_at());
                }
            }
            let dip = |at: (i32, i32)| (at.0 as f32 / p.scale, at.1 as f32 / p.scale);
            self.panel.set_pointer(PANEL_POINTER.with(|c| c.get()).map(dip));
            // The wheel moves a slider, the calendar, or the notifications under it.
            let wheel = PANEL_WHEEL.with(|v| v.replace(0));
            if wheel != 0 {
                if let Some(command) = self.panel.wheel(wheel) {
                    self.island.dock(command);
                }
            }
            if let Some(at) = PANEL_DOWN.with(|c| c.take()) {
                let (x, y) = dip(at);
                if let Some(command) = self.panel.press_down(x, y) {
                    self.island.dock(command);
                }
            }
            let dragging = PANEL_POINTER.with(|c| c.get()).map(dip).and_then(|(x, _)| self.panel.drag(x));
            if let Some(command) = dragging {
                self.island.dock(command);
            }
            if let Some((x, y, button)) = PANEL_CLICK.with(|c| c.take()) {
                self.nav_quiet();
                let (x, y) = dip((x, y));
                // The end of a drag is only that, wherever the pointer stopped.
                if let Some(command) = self.panel.drag(x) {
                    self.island.dock(command);
                }
                let was_drag = self.panel.release();
                if was_drag {
                    self.island.dock(dock::DockCommand::Refresh(false));
                }
                if !was_drag {
                    if let Some(command) = self.panel.press(x, y, button) {
                        self.island.dock(command);
                    }
                }
            }
            // Typing a password is the one time a panel takes the keyboard.
            // SAFETY: no arguments.
            let front = unsafe { GetForegroundWindow() };
            if self.panel.typing() && self.panel_typing.is_none() {
                self.panel_typing = Some(front.0 as isize);
                if let Some(hwnd) = self.panel_window.hwnd {
                    nightsky_win::focus::bring_forward(hwnd.0 as isize);
                }
                self.island.dock(dock::DockCommand::WantsText(true));
            }
            // It goes back, unless you've since clicked somewhere else.
            if !self.panel.typing() {
                if let Some(before) = self.panel_typing.take() {
                    if Some(front) == self.panel_window.hwnd {
                        nightsky_win::focus::bring_forward(before);
                    }
                    self.island.dock(dock::DockCommand::WantsText(false));
                }
            }
            // A click on the password box takes the keyboard back.
            if self.panel.take_refocus() && self.panel.typing() {
                if let Some(hwnd) = self.panel_window.hwnd {
                    nightsky_win::focus::bring_forward(hwnd.0 as isize);
                }
            }
            if let Some(text) = self.pasted.lock().unwrap_or_else(|p| p.into_inner()).take() {
                self.panel.paste(&text);
            }
            for c in PANEL_KEYS.with(|k| std::mem::take(&mut *k.borrow_mut())) {
                match c {
                    // Escape puts the panel away, unless it's leaving a password.
                    '\u{1b}' if !self.panel.typing() => {
                        self.nav_quiet();
                        self.panel.close();
                    }
                    // Ctrl+V: the clipboard is read off this thread, as the app that
                    // copied may take its time.
                    '\u{16}' => {
                        let (pasted, window) = (self.pasted.clone(), self.panel_window.hwnd.map(|h| h.0 as isize));
                        let _ = std::thread::Builder::new().name("nightsky-paste".into()).spawn(move || {
                            if let Some(nightsky_win::clipboard::Copied::Text(text)) = nightsky_win::clipboard::read() {
                                *pasted.lock().unwrap_or_else(|p| p.into_inner()) = Some(text.trim().to_string());
                                if let Some(window) = window {
                                    // SAFETY: wakes our own window's loop.
                                    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(windows::Win32::Foundation::HWND(window as *mut _)), 0, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0)) };
                                }
                            }
                        });
                    }
                    c => {
                        if let Some(command) = self.panel.typed(c) {
                            self.island.dock(command);
                        }
                    }
                }
            }
            let seen = panel::Seen { status: &self.dock.status, tray: &self.dock.tray, item: self.panel_key.as_deref().and_then(|k| match self.panel_screen.and_then(|s| self.others.iter().find(|o| o.screen == s)) { Some(o) => o.dock.item(k), None => self.dock.item(k) }) };
            let (left, _) = self.panel.place(&seen, screen_w);
            let (x, y, ..) = panel_window(left, &p);
            let area = on_screen(pixels(self.panel.area(&seen, screen_w), p.scale), (x, y));
            let (down, quick) = buttons();
            let pressed = new_press(self.buttons_down, down, quick);
            self.buttons_down = down;
            // A press on any dock is that dock's to answer: it may be opening this panel.
            if self.panel.is_open() && pressed && outside(area, self.panel_window.hwnd) && !self.dock_under_press() {
                self.nav_quiet();
                self.panel.close();
            }
            // Another app came to the front, by Alt+Tab, Start or a click: the
            // panel goes, as a flyout does. One of ours in front is the panel
            // taking the keyboard for a password.
            let front = front.0 as isize;
            match self.panel_front {
                _ if !self.panel.is_open() => self.panel_front = None,
                None => self.panel_front = Some(front),
                Some(was) if was != front && !ours(front) => {
                    self.nav_quiet();
                    self.panel.close();
                    self.panel_front = None;
                }
                _ => {}
            }
            // While open it holds Escape, which puts it away.
            if let Some(hwnd) = self.panel_window.hwnd {
                use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE};
                let open = self.panel.is_open();
                if open != self.escape_held {
                    // SAFETY: a hotkey on our own window.
                    unsafe {
                        if open {
                            self.escape_held = RegisterHotKey(Some(hwnd), ESCAPE_HOTKEY, MOD_NOREPEAT, VK_ESCAPE.0 as u32).is_ok();
                        } else {
                            let _ = UnregisterHotKey(Some(hwnd), ESCAPE_HOTKEY);
                            self.escape_held = false;
                        }
                    }
                }
            }
            // A preview goes when the pointer leaves the app and doesn't reach it.
            if self.nav.is_none() && matches!(self.panel.kind, Some(panel::PanelKind::Preview(_))) && self.panel.is_open() && !self.panel_dock_hovered() && PANEL_POINTER.with(|c| c.get()).is_none() {
                self.panel.close();
            }
        } else if self.panel_window.shown {
            self.panel_window.hide();
            self.panel_window.shown = false;
            self.panel_at = None;
            self.hidden_at = Instant::now();
        }
    }

    /// Whether the island stays off the screen now: over an exclusive game or a
    /// presentation, and over a full-screen window unless you asked for what
    /// needs you to show there too, and something does.
    fn kept_off(&self) -> bool {
        crate::fullscreen::busy() || (self.covered && !(self.options.over_full_screen && self.scene.needs_you()))
    }

    /// Over a full-screen window it was up for something that needed you, and
    /// that's been answered: it goes again.
    fn leave_full_screen(&mut self) {
        if self.covered && self.body_window.shown && self.kept_off() {
            self.body_window.hide();
            self.body_window.shown = false;
            self.hidden_at = Instant::now();
            self.scene.clear();
        }
    }

    /// Brings the island up.
    fn show_body(&mut self, now: Instant, fresh: bool) {
        if !self.body_window.shown && fresh && self.scene.wants_screen() {
            if self.kept_off() {
                self.scene.clear();
                return;
            }
            self.place = placement(&self.options, self.scene.docked());
            self.body_window.open(self.place.w, self.place.h, self.place.scale, Some(self.painted.of(Part::Island)));
            if !self.body_window.fit(self.place.w, self.place.h, self.place.scale) {
                self.not_up("island");
                return;
            }
            self.body_window.show_at(self.place.x, self.place.y, self.place.w as i32, self.place.h as i32);
            self.scene.appear();
            self.body_window.shown = true;
            self.last = now;
        }
    }

    /// The wheel comes up over the screen you work on.
    fn show_stage(&mut self, now: Instant, fresh: bool) {
        // The clear window under the wheel's is only for the switcher's pictures.
        self.stage_window.use_under(self.scene.switcher.active());
        self.paint_stage();
        if !self.stage_window.shown && fresh && self.scene.wheel_wanted() && !crate::fullscreen::busy() && self.stage_window.hwnd.is_some() {
            let p = screen_place(self.options.ui);
            self.stage_window.open(p.w, p.h, p.scale, Some(self.painted.of(Part::Wheel)));
            if self.stage_window.fit(p.w, p.h, p.scale) {
                self.stage_at = (p.x, p.y);
                self.stage_window.show_at(p.x, p.y, p.w as i32, p.h as i32);
                if !self.body_window.shown {
                    self.last = now;
                }
                self.stage_window.shown = true;
            } else {
                self.not_up("wheel");
            }
        }
    }

    fn show_stack(&mut self, now: Instant) {
        // The stack comes up over the screen you work on.
        if self.scene.stack.active() && !self.stack_window.shown && self.stack_window.hwnd.is_some() {
            let p = screen_place(1.0);
            stack::ask_for_no_border();
            // A device that was removed only says so when it's used, so what
            // was kept gets one chance before a new one is made.
            let up = self.stack_up(&p) || {
                self.stack_window.release();
                self.scene.stack.borrow_mut().forget();
                self.stack_up(&p)
            };
            if up {
                self.stack_rested = Some(false);
                self.stage_at = (p.x, p.y);
                self.stack_window.show_at(p.x, p.y, p.w as i32, p.h as i32);
                self.stack_window.shown = true;
            } else {
                // No graphics card to use: the flat rail instead, which comes
                // up on the next turn.
                self.stack_rested = None;
                self.scene.stack_failed();
                self.reopen_when(Some(now));
            }
        }
    }

    /// The pointer on an open switcher: over a window it marks it, a click
    /// picks it, a middle click or its X closes it, the wheel moves along.
    /// The app does the picking and closing, as it does for the keys. A mark
    /// waits for the pointer to move: one resting where the switcher came up
    /// marks nothing.
    fn switch_turn(&mut self) {
        let _felt = self.felt(Part::Switcher);
        let up = self.scene.switching() && self.options.switcher.mouse;
        // All windows at once is for the pointer whatever Alt+Tab is.
        self.stack_window.take_pointer(up || self.scene.switcher.over.listening());
        if self.over_turn() {
            return;
        }
        if !up {
            self.switch_rest = None;
            SWITCH_POINTER.with(|p| p.set(None));
            SWITCH_PRESS.with(|p| p.set(None));
            SWITCH_WHEEL.with(|w| w.set(0));
            if self.scene.switch_hover(None) {
                self.pending = true;
            }
            return;
        }
        if self.switch_rest.is_none() {
            self.switch_rest = Some(cursor());
        }
        let surface = if self.scene.switch_on_rail() { &self.stage_window } else { &self.stack_window };
        let Some(scale) = surface.gfx.as_ref().map(|g| g.scale) else { return };
        let dips = |(x, y): (i32, i32)| (x as f32 / scale, y as f32 / scale);
        let moved = self.switch_rest.is_some_and(|rest| rest != cursor());
        if moved {
            // Once it has moved, it marks wherever it goes.
            self.switch_rest = Some(None);
        }
        if let Some(at) = SWITCH_POINTER.with(|p| p.get()).filter(|_| moved) {
            let (x, y) = dips(at);
            let hover = self.scene.switch_hit(x, y).map(SwitchHit::index);
            if self.scene.switch_hover(hover) {
                self.pending = true;
            }
        }
        use nightsky_win::alt_tab::{CLOSE_AT, LEFT, MISSED, PICK_AT, POINTER_SHIFT, RIGHT};
        let at = |code: usize, hwnd: isize| code | (hwnd as usize) << POINTER_SHIFT;
        if let Some((x, y, middle)) = SWITCH_PRESS.with(|p| p.take()) {
            let (x, y) = dips((x, y));
            let close = self.options.switcher.close;
            let what = match self.scene.switch_hit(x, y) {
                Some(SwitchHit::Close(i)) if close => self.scene.switch_window(i).map(|h| at(CLOSE_AT, h)),
                Some(hit) if middle => close.then(|| self.scene.switch_window(hit.index())).flatten().map(|h| at(CLOSE_AT, h)),
                Some(hit) => self.scene.switch_window(hit.index()).map(|h| at(PICK_AT, h)),
                None => (!middle).then_some(MISSED),
            };
            if let Some(what) = what {
                tell_switcher(what);
            }
        }
        let wheel = SWITCH_WHEEL.with(|w| w.get());
        let notches = wheel / 120;
        if notches != 0 {
            SWITCH_WHEEL.with(|w| w.set(wheel - notches * 120));
            // Down is on, as down a list.
            for _ in 0..notches.abs() {
                tell_switcher(if notches < 0 { RIGHT } else { LEFT });
            }
        }
    }

    /// All windows at once is coming up: its key window takes the keyboard,
    /// off this thread, as the window in front may be slow to let go.
    fn over_opens(&mut self) {
        use super::windows::{OVER_KEYS, OVER_POINTER, OVER_UP, over_key_window};
        if self.over_key.is_none() {
            self.over_key = over_key_window().ok();
            self.scene.switcher.over.set_hand(window(w!("NightSky-carried"), Some(proc), true).ok());
        }
        OVER_KEYS.with(|k| k.borrow_mut().clear());
        OVER_POINTER.with(|p| p.borrow_mut().clear());
        OVER_UP.with(|u| u.set(true));
        SWITCH_WHEEL.with(|w| w.set(0));
        self.over_up = true;
        if let Some(key) = self.over_key {
            // On the screen it comes up on, which is found by the window in front.
            let p = screen_place(self.options.ui);
            super::surface::show_window(key, p.x + p.w as i32 / 2, p.y + p.h as i32 / 2, 1, 1);
            nightsky_win::focus::take_forward_soon(key.0 as isize, |_| ());
        }
    }

    /// The pointer and the keys on it; true while it's up, or going.
    fn over_turn(&mut self) -> bool {
        use super::overview::{OverSaid, Pointer};
        use super::windows::{OVER_KEYS, OVER_POINTER, over_lets_go};
        if self.over_up && !self.scene.switcher.over.listening() {
            self.over_up = false;
            over_lets_go();
            if let Some(key) = self.over_key {
                super::surface::hide_window(key);
            }
        }
        if !self.over_up {
            return self.scene.switcher.over.active();
        }
        // Taken off their lists whatever happens: with nothing on screen yet
        // the pointer has nothing to be on, but the keys still count.
        let (pointed, typed) = (OVER_POINTER.with(|p| std::mem::take(&mut *p.borrow_mut())), OVER_KEYS.with(|k| std::mem::take(&mut *k.borrow_mut())));
        let scale = self.stage_window.gfx.as_ref().map(|g| g.scale);
        // One resting where it came up marks nothing until it moves.
        let here = cursor();
        let rest = *self.switch_rest.get_or_insert(here);
        let moved = rest.is_none() || rest != here;
        if moved {
            self.switch_rest = Some(None);
        }
        for what in pointed {
            if matches!(what, Pointer::Move(..)) && !moved {
                continue;
            }
            if let Some(said) = scale.and_then(|scale| self.scene.switcher.over.pointer(what, scale)) {
                self.island.overview_said(said);
            }
        }
        for said in typed {
            // Escape with a window in the hand only puts that back.
            if matches!(said, OverSaid::Key { vk: 0x1B, .. }) && self.scene.switcher.over.escape() {
                continue;
            }
            self.island.overview_said(said);
        }
        // Read aloud by its name: the window that's marked.
        if let Some(name) = self.scene.switcher.over.named().filter(|n| *n != self.over_named)
            && let Some(key) = self.over_key
        {
            // SAFETY: our own window, a string that outlives the call.
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(key, &windows::core::HSTRING::from(name.as_str())) };
            self.over_named = name;
        }
        true
    }

    /// The stack's graphics, ready at this size.
    fn stack_up(&mut self, p: &Place) -> bool {
        self.stack_window.open(p.w, p.h, p.scale, None);
        self.stack_window.set_theme(self.painted.of(Part::Switcher));
        self.stack_window.resize(p.w, p.h, p.scale)
    }

    /// Something couldn't come up: it comes up by itself when it can try again.
    fn reopen_when(&mut self, at: Option<Instant>) {
        self.reopen_at = match (self.reopen_at, at) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }

    /// A window didn't take its size. If it has graphics they've gone bad; if
    /// it hasn't, it's waiting to try again.
    fn not_up(&mut self, name: &str) {
        let surface = if name == "island" { &self.body_window } else { &self.stage_window };
        match surface.retry_at() {
            Some(at) => self.reopen_when(Some(at)),
            None => self.lost(&format!("{name} size")),
        }
    }

    /// The one way back from lost graphics (a driver update, sleep, a hung
    /// card): every window comes down, everything made on the old device goes,
    /// and each window comes back when it's next needed, on a new one.
    fn lost(&mut self, what: &str) {
        crate::log::warn(format!("graphics lost: {what}"));
        gfx::poison();
        self.rebuild();
    }

    /// Every window comes down and comes back on new graphics, as it's needed.
    /// Whether the desktop shows through is settled as a window's graphics are
    /// made, so a change of Windows' transparency switch comes this way too.
    /// The island, its wheel, its stack and the panels, in or out of screen
    /// sharing and recording, as the setting says.
    fn keep_private(&self) {
        use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE};
        let affinity = if self.options.private || self.secret { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
        let windows = [&self.body_window, &self.stage_window, &self.panel_window, &self.stack_window].into_iter().filter_map(|s| s.hwnd).chain(self.start.hwnd()).chain(self.start.stage_hwnd()).chain(self.wallpick.hwnd()).chain(self.menu.hwnds()).chain(self.board.hwnd());
        for hwnd in windows {
            // SAFETY: our own top-level windows.
            let _ = unsafe { SetWindowDisplayAffinity(hwnd, affinity) };
        }
    }

    fn rebuild(&mut self) {
        let now = Instant::now();
        self.start.lose();
        self.menu.lose();
        self.board.lose();
        self.wallpick.lose();
        self.wallpick_says();
        self.scene.forget_device();
        self.panel.forget();
        // Once is an accident. Again so soon, it takes a moment before trying.
        let back = if self.lost_at.is_some_and(|at| now - at < RETRY * 2) { now + RETRY } else { now };
        self.lost_at = Some(now);
        for surface in [&mut self.body_window, &mut self.stage_window, &mut self.stack_window, &mut self.dock_window, &mut self.panel_window] {
            surface.lose(back);
        }
        for other in &mut self.others {
            other.window.lose(back);
        }
        self.panel_at = None;
        self.stack_rested = None;
        self.reopen_when(Some(back));
    }

    /// A stack that was cut off has nothing moving, and only a frame takes its
    /// window down.
    fn stack_left_up(&self) -> bool {
        left_up(self.stack_window.shown, self.scene.stack.active())
    }

    /// Draws a frame when one is due, or lets the graphics go after a long rest.
    fn frame(&mut self, now: Instant) {
        let island_moving = (self.body_window.shown || self.stage_window.shown) && (self.scene.animating() || self.pending);
        if (island_moving || (self.dock_window.shown && self.dock.moving()) || self.others_moving() || self.panel.moving() || self.scene.stack.active() || self.stack_left_up() || self.scene.pictures_fading() || self.start.moving() || self.wallpick.moving() || self.menu.moving() || self.board.moving()) && now >= self.next_frame {
            self.pending = false;
            // The stack is on the graphics card and takes every refresh; the
            // rest is drawn in software, where 120 a second is plenty, and a
            // wheel left alone only has a trace and a blink to keep up.
            // None of that slows down what's open over it.
            let open = self.start.moving() || self.wallpick.moving() || self.menu.moving() || self.board.moving();
            let idling = self.scene.idling(now) && !self.dock.moving() && !self.panel.moving() && !open;
            let every = if self.scene.stack.still() && !open {
                STACK_STILL_FRAME
            } else if self.scene.stack.active() {
                1.0 / 240.0
            } else if idling {
                self.scene.idle_frame()
            } else {
                1.0 / 120.0
            };
            self.next_frame = self.pacer.next(now, every);
            let dt = self.pacer.step(now.duration_since(self.last)).min(1.0 / 30.0);
            self.last = now;
            self.draw_dock(dt);
            self.draw_panel(dt);
            {
                let _felt = self.felt(Part::Start);
                self.start.step(dt);
            }
            {
                let _felt = self.felt(Part::Menu);
                self.menu.step(dt);
            }
            {
                let _felt = super::motion::felt(self.painted.all().motion);
                self.wallpick.step(dt);
                self.board.step(dt);
            }
            self.wallpick_says();
            self.scene.step(dt, now);
            self.draw_stack();
            self.draw_body(now);
            self.draw_stage(now);
        } else if self.rests() && self.hidden_at.elapsed() >= RELEASE_AFTER {
            self.rest();
        }
        if self.stage_goes_at().is_some_and(|at| now >= at) {
            self.release_stage();
        }
        if self.card_goes_at().is_some_and(|at| now >= at) {
            if let Some(g) = &self.stack_window.gfx {
                g.trim();
            }
            self.stack_window.release();
            self.scene.stack.borrow_mut().forget();
            self.stack_rested = None;
        }
    }

    /// When the wheel's renderer goes, if nothing is using it.
    fn stage_goes_at(&self) -> Option<Instant> {
        (self.stage_window.gfx.is_some() && !self.stage_window.shown).then_some(self.stage_hidden_at + STAGE_AFTER)
    }

    /// Lets go of the wheel's renderer, and of everything that would keep it.
    fn release_stage(&mut self) {
        if let Some(renderer) = self.stage_window.gfx.as_ref().map(gfx::Gfx::renderer) {
            self.scene.forget_renderer(renderer);
        }
        self.stage_window.release();
    }

    /// When the graphics card goes, if it's held for nothing.
    fn card_goes_at(&self) -> Option<Instant> {
        (self.stack_rested.is_some() && !self.stack_window.shown).then_some(self.stack_hidden_at + CARD_AFTER)
    }

    /// Nothing's up, and something is holding graphics it could let go of.
    fn rests(&self) -> bool {
        !self.body_window.shown && !self.stage_window.shown && !self.stack_window.shown && !self.panel_window.shown && (self.body_window.gfx.is_some() || self.stage_window.gfx.is_some() || self.panel_window.gfx.is_some() || self.stack_rested == Some(false))
    }

    fn draw_dock(&mut self, dt: f32) {
        let _felt = self.felt(Part::Dock);
        if self.dock_window.shown && self.dock.moving() {
            self.dock.step(dt);
            let p = &self.dock_place_now;
            let (vw, vh) = (p.w as f32 / p.scale, p.h as f32 / p.scale);
            // The window only takes the pointer where the dock is.
            self.dock_window.take_pointer_in(pixels(self.dock.area(self.dock_painted.island_form, vw, vh), p.scale));
            if let Err(e) = self.dock_window.draw(|g| self.scene.with_icons(|icons| self.dock.draw(g, icons))) {
                self.lost(&format!("dock frame: {e}"));
                return;
            }
        }
        let mut failed = None;
        for other in &mut self.others {
            if other.window.shown && other.dock.moving() {
                other.dock.step(dt);
                let p = other.place;
                let (vw, vh) = (p.w as f32 / p.scale, p.h as f32 / p.scale);
                other.window.take_pointer_in(pixels(other.dock.area(self.dock_painted.island_form, vw, vh), p.scale));
                let scene = &mut self.scene;
                if let Err(e) = other.window.draw(|g| scene.with_icons(|icons| other.dock.draw(g, icons))) {
                    failed = Some(e);
                    break;
                }
            }
        }
        if let Some(e) = failed {
            self.lost(&format!("another screen's dock frame: {e}"));
        }
    }

    fn draw_panel(&mut self, dt: f32) {
        let _felt = self.felt(Part::Dock);
        if self.panel.moving() {
            self.panel.step(dt);
            let p = &self.panel_place();
            let screen_w = p.w as f32 / p.scale;
            let seen = panel::Seen { status: &self.dock.status, tray: &self.dock.tray, item: self.panel_key.as_deref().and_then(|k| match self.panel_screen.and_then(|s| self.others.iter().find(|o| o.screen == s)) { Some(o) => o.dock.item(k), None => self.dock.item(k) }) };
            if self.panel.kind.is_some() && self.panel_window.gfx.is_some() {
                if let Some(hwnd) = self.panel_window.hwnd {
                    let (left, _) = self.panel.place(&seen, screen_w);
                    let area = self.panel.area(&seen, screen_w);
                    let (x, y, w, h) = panel_window(left, p);
                    self.panel_window.take_pointer_in(pixels(area, p.scale));
                    if self.panel_at != Some((x, y)) {
                        self.panel_at = Some((x, y));
                        self.panel_window.show_at(x, y, w as i32, h as i32);
                    }
                    self.panel.set_origin(x, y, p.scale);
                    // A tray icon's app hears the pointer come and go, as the taskbar tells it.
                    let hovered = self.panel.tray_hovered();
                    if hovered != self.tray_hover {
                        if let Some((owner, id)) = self.tray_hover {
                            self.island.dock(dock::DockCommand::TrayHover { owner, id, on: false });
                        }
                        if let Some((owner, id)) = hovered {
                            self.island.dock(dock::DockCommand::TrayHover { owner, id, on: true });
                        }
                        self.tray_hover = hovered;
                    }
                    self.panel.place_thumbs(hwnd, &seen, p.scale, screen_w);
                    let found = |key: &str| self.scene.art_of(key);
                    if let Err(e) = self.panel_window.draw(|g| self.panel.draw(g, &seen, screen_w, &found)) {
                        self.lost(&format!("panel frame: {e}"));
                    }
                }
            }
        }
    }

    fn draw_stack(&mut self) {
        let _felt = self.felt(Part::Switcher);
        if self.stack_window.shown {
            if self.scene.stack.active() {
                let found = |key: &str| self.scene.art_of(key);
                if let Err(e) = self.stack_window.draw(|g| self.scene.stack_ref().borrow_mut().draw(g, self.stage_at, &found)) {
                    self.lost(&format!("stack frame: {e}"));
                    return;
                }
            }
            if !self.scene.stack.active() {
                // The last frame stays in the window's picture, and would be
                // back behind the next wheel to use the window.
                let cleared = self.stack_window.draw(|g| {
                    g.begin();
                    if let Some(glass) = &g.glass {
                        glass.clear();
                    }
                });
                if let Err(e) = cleared {
                    self.lost(&format!("stack frame: {e}"));
                    return;
                }
                self.stack_window.hide();
                self.stack_window.shown = false;
                // What the captures held comes back now, not whenever the driver feels like it.
                if let Some(g) = &self.stack_window.gfx {
                    g.trim();
                }
                self.hidden_at = Instant::now();
                self.stack_hidden_at = self.hidden_at;
            }
        }
    }

    fn draw_body(&mut self, now: Instant) {
        if self.body_window.shown {
            if let Err(e) = self.body_window.draw(|g| self.scene.draw(g, now)) {
                self.lost(&format!("island frame: {e}"));
                return;
            }
            if self.scene.gone() {
                self.body_window.hide();
                self.body_window.shown = false;
                self.hidden_at = Instant::now();
            }
        }
    }

    fn draw_stage(&mut self, now: Instant) {
        if self.stage_window.shown {
            #[cfg(test)]
            let (began, placed, painted) = (gfx::counter_now(), std::cell::Cell::new(0.0), std::cell::Cell::new(0.0));
            let drawn = self.stage_window.draw(|g| {
                if let Some(previews) = self.previews {
                    let (vw, vh) = (g.width as f32 / g.scale, g.height as f32 / g.scale);
                    self.scene.switcher.place(previews, vw, vh, g.scale, self.stage_at);
                }
                #[cfg(test)]
                placed.set(gfx::counter_now());
                self.scene.draw_wheel(g, now, g.scale, self.stage_at);
                #[cfg(test)]
                painted.set(gfx::counter_now());
            });
            if let Err(e) = drawn {
                self.lost(&format!("wheel frame: {e}"));
                return;
            }
            #[cfg(test)]
            STAGE_FRAMES.lock().unwrap().push([began, placed.get(), painted.get(), gfx::counter_now()]);
            if self.scene.wheel_gone() {
                self.stage_window.hide();
                self.stage_window.shown = false;
                self.hidden_at = Instant::now();
                self.stage_hidden_at = self.hidden_at;
            }
        }
    }

    fn rest(&mut self) {
        self.body_window.release();
        self.release_stage();
        self.panel_window.release();
        self.panel.forget();
        // The stack keeps its device, a tiny buffer and nothing else.
        self.scene.stack.borrow_mut().rest();
        if self.stack_window.gfx.is_some() {
            if !self.stack_window.resize(16, 16, 1.0) {
                self.lost("stack at rest");
                return;
            }
            self.stack_rested = Some(true);
        }
        // The dock keeps its icons; everything else can go.
        self.scene.forget_covers();
        // Only with no dock at all: one that's away over a game comes back.
        if !self.dock.on {
            self.scene.forget_bitmaps();
        }
    }
}

/// Where `dock`, in its window at `p`, stands when it's up: in DIPs on the
/// desktop at that screen's scale, for Start to stand on.
pub(super) fn start_dock_rect(dock: &Dock, form: nightsky_theme::Form, p: &Place) -> super::start::place::Rect {
    let r = dock.bar_at_rest(form, p.w as f32 / p.scale, p.h as f32 / p.scale);
    super::start::place::Rect::new(p.x as f32 / p.scale + r.left, p.y as f32 / p.scale + r.top, r.right - r.left, r.bottom - r.top)
}

/// A window still up for something that has gone.
fn left_up(shown: bool, active: bool) -> bool {
    shown && !active
}

/// A window of Project Night Sky's own.
fn ours(hwnd: isize) -> bool {
    let mut pid = 0;
    // SAFETY: reads the window's process id.
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(windows::Win32::Foundation::HWND(hwnd as *mut _), Some(&mut pid)) };
    pid == std::process::id()
}

/// Another screen's dock: its screen, what it shows, its window and its place.
struct OtherDock {
    screen: isize,
    dock: Dock,
    window: Surface,
    place: Place,
}

/// How long the show/hide key shows an empty island's line with no pointer there.
const TOGGLE_SHOWS_MS: u64 = 3000;

/// The hover strip takes files dropped on it, for the shelf.
fn take_shelf_drops(strip: windows::Win32::Foundation::HWND) -> bool {
    let taken = nightsky_win::drop::accept(strip, |d| ISLAND_DRAGS.with(|q| q.borrow_mut().push(d)));
    if !taken {
        crate::log::warn("the island can't take dropped files for its shelf");
    }
    taken
}

#[cfg(test)]
mod tests {
    use super::left_up;

    #[test]
    fn a_stack_cut_off_with_its_window_up_still_gets_a_frame() {
        assert!(left_up(true, false));
        assert!(!left_up(true, true));
        assert!(!left_up(false, false));
    }

    // Start asks for the weather as it opens, without the dashboard ever having
    // opened: the first open, then at most every half hour, and never with its
    // section off.
    #[test]
    fn start_asks_for_the_weather_on_open() {
        use super::{Duration, Instant, WEATHER_EVERY, weather_due};
        use crate::island::start_parts::{Section, StartData};
        let now = Instant::now();
        let mut data = StartData::default();
        assert!(data.wants_weather() && weather_due(data.wants_weather(), None, now), "never fetched: Start asks on its first open");
        assert!(!weather_due(true, Some(now), now + Duration::from_secs(10 * 60)), "kept for half an hour");
        assert!(weather_due(true, Some(now), now + WEATHER_EVERY + Duration::from_secs(1)), "then asked again");
        data.hide(&[Section::Weather]);
        assert!(!weather_due(data.wants_weather(), None, now), "its section off: never asked");
    }
}
