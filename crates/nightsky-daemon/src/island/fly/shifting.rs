//! When windows morph, open and arrive, and their hiding while they do.
//!
//! A morph is heard two ways. Project Night Sky's own changes (the dial's arrange,
//! maximize from the wheel) are asked for first: the window's picture is
//! taken, put up over it, the window hidden, and only then changed. Changes
//! made by Windows or the app (the maximize button, a title-bar double-click,
//! Win+arrows, a drag to an edge, Snap Layouts, an app maximizing itself)
//! are heard as the window in front moves: it's hidden at once, and its
//! picture morphs from where it was. A picture taken a moment before (a
//! press on the title bar or the maximize button, the pointer resting on
//! it, Win going down, a drag starting) is used when it still fits.
//!
//! Every hidden window is written down first (`nightsky_win::hide`), and a
//! guard process shows it again if this one dies; none stays hidden past
//! its deadline.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use nightsky_theme::Motion;
use nightsky_win::hide::{self, Hidden, How, Route};
use nightsky_win::window_motion::{self as wm, Change, Event, Happened, Rect};
use serde_json::{Value, json};

use super::super::mass::{Class, Move, Weight};
use super::flight::Way;
use super::gpu::Picture;
use super::shift::{Kind, Shift, part_now, room};
use super::{State, Then, docks, may_fly};

/// How long Project Night Sky's own morph waits for the window's picture, at most.
const PICTURE_WAIT: Duration = Duration::from_millis(40);
/// How long a picture taken before a change is good for.
const FRESH_KEEP: Duration = Duration::from_secs(3);
/// A picture this new isn't taken again.
const FRESH_AGAIN: Duration = Duration::from_millis(500);
/// The most pictures kept ahead of a change.
const FRESH_MOST: usize = 4;
/// How long after the dock starts an app its window comes out of the icon.
const LAUNCH_KEEP: Duration = Duration::from_secs(6);
/// Minimizes or restores started this close together are one group (Show
/// desktop, Win+M, the Show desktop item).
const GROUP: Duration = Duration::from_millis(250);
/// The most windows of a group that fly; the rest go at once.
pub const GROUP_FLIGHTS: usize = 8;
/// How long a window just come to the front settles before a change of its
/// size is taken for a snap.
const SETTLE: Duration = Duration::from_millis(200);
/// A picture a couple of pixels off its window's size is still its.
const SAME_SIZE: i32 = 2;
/// Above the effect's own time, how long a window may stay hidden.
const HIDE_SPARE_MS: u64 = 400;

/// The hidden windows' table: the real one, or a check's own.
pub fn table() -> (PathBuf, String) {
    #[cfg(test)]
    {
        let pid = std::process::id();
        (std::env::temp_dir().join(format!("nightsky-check-hidden-{pid}.bin")), format!("NightSky-check-hidden-{pid}"))
    }
    #[cfg(not(test))]
    {
        (crate::paths::hidden_file(), crate::paths::HIDDEN_TABLE.to_string())
    }
}

/// Starts the process that shows hidden windows again if this one dies,
/// or one is left hidden past its deadline. A check starts its own.
pub fn start_guard() -> Option<std::process::Child> {
    #[cfg(test)]
    {
        None
    }
    #[cfg(not(test))]
    {
        let exe = std::env::current_exe().ok()?;
        nightsky_win::process::spawn_beyond_job(std::process::Command::new(exe).arg("--guard-windows").arg(std::process::id().to_string())).ok()
    }
}

/// How long the last frame stays up over a window shown again, for it to
/// be on screen first: a cloak comes off with the next frame; a see-through
/// window is painted again; a UWP frame paints late after a cloak.
pub fn hold_for(hidden: &Hidden) -> Duration {
    let frame = hide::is_frame(hidden.hwnd);
    Duration::from_millis(match (hidden.route, frame) {
        (Route::Cloak, false) => 10,
        (Route::Layered, false) => 20,
        (Route::Layered, true) => 60,
        (Route::Cloak, true) => 150,
    })
}

/// The events of one batch with repeats of a window's move dropped: the
/// same window's moves can be heard twice (its drag and the front watch).
pub fn once_each(events: Vec<Event>) -> Vec<Event> {
    let mut out: Vec<Event> = Vec::with_capacity(events.len());
    for e in events {
        if e.what == Happened::Moved && out.iter().any(|o| o.what == Happened::Moved && o.hwnd == e.hwnd) {
            continue;
        }
        out.push(e);
    }
    out
}

/// A move whose time is exactly `ms`, on Medium's curve.
fn exactly(ms: f32) -> Move {
    Move::with(Class::Medium, ms, Weight::of(Motion::Snap, false))
}

/// What `nightsky status` says of the last morph, opening or arrival.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    kind: &'static str,
    /// What started it.
    trigger: &'static str,
    /// From what started it (or Project Night Sky's ask) to its first frame, ms.
    first_ms: f32,
    frames: u32,
    worst_ms: f32,
    /// It had the window's picture from before.
    picture: bool,
    /// How far its last frame was from where the window is, pixels.
    off_px: f32,
    /// Which frame was the longest, and its overlay's making, first draw and showing, ms.
    worst_at: u32,
    worst_parts: [f32; 3],
    stages: [f32; 3],
    /// Frames skipped because DWM was behind.
    skipped: u32,
    /// Its longest frame of its own work, less its waits on DWM.
    own_ms: f32,
}

impl Done {
    pub fn json(&self) -> Value {
        json!({
            "kind": self.kind,
            "trigger": self.trigger,
            "first_frame_ms": self.first_ms,
            "frames": self.frames,
            "worst_frame_ms": self.worst_ms,
            "picture": self.picture,
            "off_px": self.off_px,
            "worst_frame": self.worst_at,
            "skipped": self.skipped,
            "worst_own_frame_ms": self.own_ms,
            "worst_parts_ms": { "draw": self.worst_parts[0], "present": self.worst_parts[1], "thumbnail": self.worst_parts[2] },
            "overlay_ms": self.stages[0],
            "first_draw_ms": self.stages[1],
            "show_ms": self.stages[2],
        })
    }
}

/// A shift on screen, and its window hidden under it.
pub struct Moving {
    pub shift: Shift,
    hidden: Option<Hidden>,
    /// Landed, and its last frame up until the window shows, until this.
    held_until: Option<Instant>,
    trigger: &'static str,
    first_ms: f32,
    picture: bool,
    /// Times its cloak was put back after something else lifted it.
    cloaked_again: u8,
}

/// A picture taken a moment before a window may change.
struct Fresh {
    hwnd: isize,
    /// Where you saw it then.
    at: Rect,
    zoomed: bool,
    grab: Option<u64>,
    picture: Option<Picture>,
    since: Instant,
    /// Kept while its window is dragged.
    dragging: bool,
}

/// Project Night Sky's own change, waiting a moment for the window's picture.
struct Pending {
    hwnd: isize,
    change: Change,
    asked: Instant,
    grab: u64,
    at: Rect,
    zoomed: bool,
}

/// The window in front, watched for changes of size.
struct Front {
    hwnd: isize,
    at: Rect,
    zoomed: bool,
    iconic: bool,
    monitor: isize,
    pid: u32,
    /// When it came to the front, or back from minimized: its place settles
    /// for a moment after.
    since: Instant,
    _moving: wm::Hooks,
}

/// An app the dock started.
struct Launch {
    key: String,
    program: Option<String>,
    at: Instant,
}

#[derive(Default)]
pub struct Shifting {
    pub shifts: Vec<Moving>,
    fresh: Vec<Fresh>,
    pending: Vec<Pending>,
    front: Option<Front>,
    watching: bool,
    shows: Option<wm::Hooks>,
    launches: Vec<Launch>,
    group: Vec<Instant>,
    /// Windows Project Night Sky is bringing back from minimized itself, and when.
    pub restoring: HashMap<isize, Instant>,
    /// The window in a move or size loop, and whether it was maximized as
    /// it began.
    drag: Option<(isize, bool)>,
    pub count: u64,
    pub done: Option<Done>,
}

impl Shifting {
    /// Nothing is hidden or about to be.
    pub fn idle(&self) -> bool {
        self.shifts.is_empty() && self.pending.is_empty()
    }

    /// Starts or stops hearing the window in front (morphs) and windows
    /// opening.
    pub fn listen(&mut self, morph: bool, open: bool) {
        // Shows are heard for morphs too: a window that came forward before
        // it showed is taken as the one in front as it shows.
        let shows = open || morph;
        if shows != self.shows.is_some() {
            self.shows = shows.then(|| wm::watch_shows(false));
        }
        if morph != self.watching {
            self.watching = morph;
            if morph {
                self.front(wm::foreground());
            } else {
                self.front = None;
                self.fresh.clear();
                self.drag = None;
            }
        }
    }

    /// A window came to the front: its moves are heard now.
    pub fn front(&mut self, hwnd: isize) {
        // A window hidden while it arrives comes to the front hidden.
        let arriving = self.shifts.iter().any(|m| m.shift.hwnd == hwnd);
        if !self.watching || hwnd == 0 || wm::ours(hwnd) || !(may_fly(hwnd) || arriving || hide::launching(hwnd)) {
            return;
        }
        let Some(at) = wm::visible(hwnd) else { return };
        let pid = wm::process_of(hwnd);
        let mut since = Instant::now();
        let hooks = match self.front.take() {
            Some(f) if f.pid == pid => {
                // The same window still in front keeps its time; one back from
                // minimized starts settling now.
                if f.hwnd == hwnd && !f.iconic {
                    since = f.since;
                }
                f._moving
            }
            _ => wm::watch_moving(pid, false),
        };
        let monitor = wm::screen_of(hwnd).map_or(0, |s| s.0);
        self.front = Some(Front { hwnd, at, zoomed: wm::zoomed(hwnd), iconic: wm::iconic(hwnd), monitor, pid, since, _moving: hooks });
    }

    pub fn drag_started(&mut self, hwnd: isize) {
        self.drag = Some((hwnd, wm::zoomed(hwnd)));
        // A window dragged is the one in front.
        if self.front.as_ref().is_none_or(|f| f.hwnd != hwnd) {
            self.front(hwnd);
        }
    }

    pub fn drag_ended(&mut self, hwnd: isize) {
        if self.drag.is_some_and(|(h, _)| h == hwnd) {
            self.drag = None;
        }
        // Its picture is kept a moment more, for Windows' snap as it's let go.
        for f in self.fresh.iter_mut().filter(|f| f.hwnd == hwnd) {
            f.dragging = false;
            f.since = Instant::now();
        }
    }

    /// A window came back from minimized: where it is now.
    pub fn came_back(&mut self, hwnd: isize) {
        if let Some(f) = self.front.as_mut().filter(|f| f.hwnd == hwnd) {
            f.iconic = false;
            f.since = Instant::now();
            if let Some(at) = wm::visible(hwnd) {
                f.at = at;
            }
            f.zoomed = wm::zoomed(hwnd);
        }
    }

    pub fn launched(&mut self, key: String, program: Option<String>, at: Instant) {
        self.launches.retain(|l| l.key != key && at.duration_since(l.at) < LAUNCH_KEEP);
        self.launches.push(Launch { key, program, at });
    }

    /// The dock icon a window just opened comes out of: its app was started
    /// from the dock a moment ago (its program is the one started, or its
    /// process started since).
    fn launch_for(&mut self, hwnd: isize, now: Instant) -> Option<Rect> {
        self.launches.retain(|l| now.duration_since(l.at) < LAUNCH_KEEP);
        let pid = wm::process_of(hwnd);
        let program = wm::program_of(pid);
        let age = wm::age_of(pid);
        let i = self.launches.iter().rposition(|l| {
            let same = l.program.as_ref().is_some_and(|p| program.as_ref() == Some(p));
            let since = age.is_some_and(|a| a <= now.duration_since(l.at) + Duration::from_millis(50));
            same || since
        })?;
        let launch = self.launches.remove(i);
        docks::icon_at(&launch.key)
    }

    /// Room for one more flight in the group starting about `at`.
    pub fn group_room(&mut self, at: Instant) -> bool {
        self.group.retain(|t| at.saturating_duration_since(*t) < GROUP && t.saturating_duration_since(at) < GROUP);
        if self.group.len() >= GROUP_FLIGHTS {
            return false;
        }
        self.group.push(at);
        true
    }

    /// The picture taken of `hwnd` a moment ago, if it's of the size it is
    /// at `at` (and, with `placed`, where it is too).
    fn take_fresh(&mut self, hwnd: isize, at: Rect, placed: bool) -> Option<(Picture, bool)> {
        let i = self.fresh.iter().position(|f| {
            let size = (f.at.width() - at.width()).abs() <= SAME_SIZE && (f.at.height() - at.height()).abs() <= SAME_SIZE;
            let place = !placed || ((f.at.left - at.left).abs() <= SAME_SIZE && (f.at.top - at.top).abs() <= SAME_SIZE);
            f.hwnd == hwnd && f.picture.is_some() && size && place
        })?;
        let f = self.fresh.remove(i);
        Some((f.picture?, f.zoomed))
    }

    /// How long it may sleep: until a pending morph stops waiting.
    pub fn sleep(&self, now: Instant) -> Option<Duration> {
        self.pending.iter().map(|p| (p.asked + PICTURE_WAIT).saturating_duration_since(now)).min()
    }
}

/// Where a change puts what you see of a window, as best known before it's
/// done (a morph follows the window, so this only sizes its overlay).
fn guess(hwnd: isize, change: Change, from: Rect) -> Rect {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, WINDOWPLACEMENT};
    let Some((_, screen, work)) = wm::screen_of(hwnd) else { return from };
    match change {
        Change::Maximize => work,
        Change::Seen(r) => r,
        Change::Outer(r) => {
            let (l, t, rr, b) = wm::border_of(wm::frame_of(hwnd));
            Rect::new(r.left + l, r.top + t, r.right - rr, r.bottom - b)
        }
        Change::Restore => {
            let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            // SAFETY: reads into a local struct sized as told.
            if unsafe { GetWindowPlacement(windows::Win32::Foundation::HWND(hwnd as *mut _), &mut place) }.is_err() {
                return from;
            }
            wm::picture_place(wm::on_screen(Rect::from(place.rcNormalPosition), false, screen, work), false, wm::frame_of(hwnd)).0
        }
    }
}

/// The screens `a` and `b` are on, as one rectangle.
fn screens_of(a: Rect, b: Rect) -> Rect {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect};
    let monitor = |r: Rect| {
        let rect = windows::Win32::Foundation::RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: monitor queries with an initialised out struct.
        unsafe { GetMonitorInfoW(MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST), &mut info).as_bool().then(|| Rect::from(info.rcMonitor)) }
    };
    match (monitor(a), monitor(b)) {
        (Some(x), Some(y)) => Rect::new(x.left.min(y.left), x.top.min(y.top), x.right.max(y.right), x.bottom.max(y.bottom)),
        (Some(x), None) | (None, Some(x)) => x,
        (None, None) => Rect::new(a.left.min(b.left), a.top.min(b.top), a.right.max(b.right), a.bottom.max(b.bottom)),
    }
}

/// How far apart two places are: their edges' largest gap, in pixels.
pub(super) fn off(a: [f32; 4], b: Rect) -> f32 {
    [a[0] - b.left as f32, a[1] - b.top as f32, a[2] - b.right as f32, a[3] - b.bottom as f32].into_iter().map(f32::abs).fold(0.0, f32::max)
}

impl State {
    /// A window may change size soon (a press on its title bar or maximize
    /// button, the pointer resting there, Win down, a drag starting): its
    /// picture is taken now, for the morph if it comes.
    pub(super) fn pre_grab(&mut self, hwnd: isize, dragging: bool) {
        if !self.on.morph || hwnd == 0 || !may_fly(hwnd) || wm::iconic(hwnd) {
            return;
        }
        let Some(at) = wm::visible(hwnd) else { return };
        let now = Instant::now();
        if let Some(f) = self.sh.fresh.iter_mut().find(|f| f.hwnd == hwnd && f.at == at && now.duration_since(f.since) < FRESH_AGAIN) {
            f.dragging |= dragging;
            f.since = now;
            return;
        }
        let Some(grab) = self.grab(hwnd, part_now(hwnd)) else { return };
        self.sh.fresh.retain(|f| f.hwnd != hwnd);
        if self.sh.fresh.len() >= FRESH_MOST {
            self.sh.fresh.remove(0);
        }
        self.sh.fresh.push(Fresh { hwnd, at, zoomed: wm::zoomed(hwnd), grab: Some(grab), picture: None, since: now, dragging });
    }

    /// A picture came: one taken ahead of a change, or one a morph of
    /// Project Night Sky's waits on. Anything else is given back.
    pub(super) fn shift_grabbed(&mut self, id: u64, shown: bool, picture: Option<Picture>) -> Option<Picture> {
        if let Some(f) = self.sh.fresh.iter_mut().find(|f| f.grab == Some(id)) {
            f.grab = None;
            f.picture = picture.filter(|_| shown);
            return None;
        }
        if let Some(i) = self.sh.pending.iter().position(|p| p.grab == id) {
            let p = self.sh.pending.remove(i);
            let picture = picture.filter(|_| shown).map(|pic| (pic, p.zoomed));
            self.morph_go(p.hwnd, Some(p.change), p.at, picture, p.asked, "nightsky", false);
            return None;
        }
        picture
    }

    /// Morphs Project Night Sky's waiting for their pictures go ahead without.
    pub(super) fn expire_shifts(&mut self, now: Instant) {
        while let Some(i) = self.sh.pending.iter().position(|p| now.duration_since(p.asked) >= PICTURE_WAIT) {
            let p = self.sh.pending.remove(i);
            self.morph_go(p.hwnd, Some(p.change), p.at, None, p.asked, "nightsky", false);
        }
        self.sh.fresh.retain(|f| f.dragging || now.duration_since(f.since) < FRESH_KEEP);
        self.sh.restoring.retain(|_, at| now.duration_since(*at) < Duration::from_secs(1));
    }

    /// Project Night Sky changes `hwnd` (`change`, asked at `asked`): its picture first,
    /// then it changes hidden while the picture morphs.
    pub(super) fn morph_ours(&mut self, hwnd: isize, change: Change, asked: Instant) {
        let busy = self.sh.shifts.iter().any(|m| m.shift.hwnd == hwnd) || self.sh.pending.iter().any(|p| p.hwnd == hwnd);
        let at = wm::visible(hwnd);
        let can = self.on.morph && self.gpu.is_some() && may_fly(hwnd) && !wm::iconic(hwnd) && !busy;
        let Some(at) = at.filter(|_| can) else {
            // Done at once (a morph under way follows it).
            change.apply(hwnd);
            return;
        };
        self.glides.retain(|g| g.hwnd != hwnd);
        if let Some(picture) = self.sh.take_fresh(hwnd, at, true) {
            return self.morph_go(hwnd, Some(change), at, Some(picture), asked, "nightsky", false);
        }
        match self.grab(hwnd, part_now(hwnd)) {
            Some(grab) => self.sh.pending.push(Pending { hwnd, change, asked, grab, at, zoomed: wm::zoomed(hwnd) }),
            None => self.morph_go(hwnd, Some(change), at, None, asked, "nightsky", false),
        }
    }

    /// The window in front moved: if its size, its maximized state or its
    /// screen changed (and it's not being dragged by its border, nor moving
    /// by Project Night Sky's hand), it morphs from where it was.
    pub(super) fn front_moved(&mut self, hwnd: isize, at: Instant) {
        let Some(f) = self.sh.front.as_mut().filter(|f| f.hwnd == hwnd) else { return };
        let Some(now_at) = wm::visible(hwnd) else { return };
        let (zoomed, iconic) = (wm::zoomed(hwnd), wm::iconic(hwnd));
        let monitor = wm::screen_of(hwnd).map_or(f.monitor, |s| s.0);
        let (was_at, was_zoomed, was_iconic, was_monitor, since) = (f.at, f.zoomed, f.iconic, f.monitor, f.since);
        (f.at, f.zoomed, f.iconic, f.monitor) = (now_at, zoomed, iconic, monitor);
        // Minimizing and coming back fly their own way; back, it settles.
        if iconic || was_iconic {
            f.since = at;
            return;
        }
        let sized = (now_at.width() - was_at.width()).abs() > SAME_SIZE || (now_at.height() - was_at.height()).abs() > SAME_SIZE;
        if !(sized || zoomed != was_zoomed || monitor != was_monitor) {
            return;
        }
        // Project Night Sky's own: already morphing, waiting for its picture, gliding or flying.
        let ours = self.sh.shifts.iter().any(|m| m.shift.hwnd == hwnd)
            || self.sh.pending.iter().any(|p| p.hwnd == hwnd)
            || self.glides.iter().any(|g| g.hwnd == hwnd)
            || self.flights.iter().any(|fl| fl.flight.hwnd == hwnd)
            || self.minimizing.contains_key(&hwnd);
        if ours || !may_fly(hwnd) {
            return;
        }
        let mut tracking = false;
        let mut trigger = if zoomed && !was_zoomed {
            "maximize"
        } else if was_zoomed && !zoomed {
            "restore"
        } else if monitor != was_monitor {
            "screen"
        } else {
            "snap"
        };
        // A window just come to the front (or back from minimized) is still
        // settling: seen a few pixels off as it restores, it isn't snapped.
        // Maximizing isn't held: a click on a window behind brings it
        // forward a moment before its button maximizes it.
        if matches!(trigger, "snap" | "screen") && at.saturating_duration_since(since) < SETTLE {
            return;
        }
        if let Some((_, started_zoomed)) = self.sh.drag.filter(|d| d.0 == hwnd) {
            if started_zoomed && was_zoomed && !zoomed {
                // Dragged off maximized: it follows the pointer as it shrinks.
                trigger = "drag off maximized";
                tracking = true;
            } else if wm::button_held() {
                // Sized by its border, or across screens of another scale.
                return;
            }
        }
        if wm::screen_of(hwnd).is_some_and(|(_, screen, _)| wm::full_screen(hwnd, now_at, screen)) {
            return;
        }
        let picture = self.sh.take_fresh(hwnd, was_at, false);
        self.morph_go(hwnd, None, was_at, picture, at, trigger, tracking);
    }

    /// Morphs `hwnd` from `from`: Project Night Sky's own `change` (done once the
    /// picture is up over it and it's hidden), or one done already (hidden
    /// now). `tracking`: it follows the pointer, anywhere on its screens.
    #[allow(clippy::too_many_arguments)]
    fn morph_go(&mut self, hwnd: isize, change: Option<Change>, from: Rect, picture: Option<(Picture, bool)>, started: Instant, trigger: &'static str, tracking: bool) {
        let frame = hide::is_frame(hwnd);
        // A UWP frame paints nothing while hidden: with no picture, no morph.
        if (frame && picture.is_none()) || self.hider.is_none() {
            if let Some(change) = change {
                change.apply(hwnd);
            }
            return;
        }
        let to = match change {
            Some(c) => guess(hwnd, c, from),
            None => wm::visible(hwnd).unwrap_or(from),
        };
        let screens = screens_of(from, to);
        let area = if tracking { screens } else { room(from, to, wm::scale_of(hwnd), super::flight::shadows_on(), screens) };
        let limit = self.settings.morph_ms as u64 + HIDE_SPARE_MS;
        let mv = exactly(self.settings.morph_ms);
        let has_picture = picture.is_some();
        let (picture, square) = picture.map_or((None, false), |(p, s)| (Some(p), s));
        let (Some(gpu), Some(hider)) = (self.gpu.as_ref(), self.hider.as_mut()) else { return };
        let Some(mut shift) = Shift::new(gpu, hwnd, Kind::Morph, from, to, area, mv, picture, square, !frame) else {
            if let Some(change) = change {
                change.apply(hwnd);
            }
            return;
        };
        let hidden = match change {
            Some(change) => {
                // Up over the window first, then it hides and changes.
                shift.start(gpu);
                // SAFETY: waits for DWM to put the frame up.
                let _ = unsafe { windows::Win32::Graphics::Dwm::DwmFlush() };
                let hidden = hider.hide(hwnd, How::Suited, limit);
                change.apply(hwnd);
                let Some(hidden) = hidden else { return };
                hidden
            }
            None => {
                let Some(hidden) = hider.hide(hwnd, How::Suited, limit) else { return };
                shift.start(gpu);
                hidden
            }
        };
        let first_ms = started.elapsed().as_secs_f32() * 1000.0;
        self.sh.shifts.push(Moving { shift, hidden: Some(hidden), held_until: None, trigger, first_ms, picture: has_picture, cloaked_again: 0 });
        self.sh.count += 1;
    }

    /// A window's cloak was lifted: one hidden for its motion is cloaked
    /// again. Windows lifts its own brief cloak of a window just shown a few
    /// ms in, and Project Night Sky's goes with it (File Explorer's windows were on
    /// screen at once, under their rise). Three times at most, so nothing
    /// is fought over.
    pub(super) fn uncloaked(&mut self, hwnd: isize) {
        let Some(hider) = self.hider.as_mut() else { return };
        for m in self.sh.shifts.iter_mut().filter(|m| m.shift.hwnd == hwnd && m.held_until.is_none()) {
            if let Some(hidden) = m.hidden.as_ref() {
                if m.cloaked_again < 3 && hider.cloak_again(hidden) {
                    m.cloaked_again += 1;
                }
            }
        }
    }

    /// A window was shown: one an app opened rises in place, or comes out
    /// of its dock icon when the dock started it.
    pub(super) fn opened(&mut self, hwnd: isize, at: Instant) {
        // Windows cloaks a window for a few ms as it first shows: that's no
        // reason to let it open unseen (a window on another desktop is).
        let launching = hide::launching(hwnd);
        if !(may_fly(hwnd) || launching) || !wm::opens(hwnd) || (hide::cloaked(hwnd) && !launching) || hide::is_frame(hwnd) || wm::iconic(hwnd) {
            return;
        }
        if self.sh.shifts.iter().any(|m| m.shift.hwnd == hwnd) {
            return;
        }
        let Some(to) = wm::visible(hwnd) else { return };
        if wm::screen_of(hwnd).is_none_or(|(_, screen, _)| wm::full_screen(hwnd, to, screen)) {
            return;
        }
        let limit = self.settings.open_ms as u64 + HIDE_SPARE_MS;
        if self.gpu.is_none() {
            return;
        }
        // Hidden first, before it's painted on screen; then where it comes from.
        let Some(hidden) = self.hider.as_mut().and_then(|h| h.hide(hwnd, How::New, limit)) else { return };
        let icon = self.sh.launch_for(hwnd, at);
        let (Some(gpu), Some(hider)) = (self.gpu.as_ref(), self.hider.as_mut()) else { return };
        let (kind, from, trigger) = match icon {
            Some(icon) => (Kind::Out, icon, "dock"),
            None => (Kind::Rise, to, "open"),
        };
        let area = room(from, to, wm::scale_of(hwnd), super::flight::shadows_on(), screens_of(from, to));
        let Some(mut shift) = Shift::new(gpu, hwnd, kind, from, to, area, exactly(self.settings.open_ms), None, false, true) else {
            hider.reveal(hidden);
            return;
        };
        shift.start(gpu);
        let first_ms = at.elapsed().as_secs_f32() * 1000.0;
        self.sh.shifts.push(Moving { shift, hidden: Some(hidden), held_until: None, trigger, first_ms, picture: false, cloaked_again: 0 });
        self.sh.count += 1;
    }

    /// Project Night Sky brings `hwnd` (not minimized) to the front: it arrives,
    /// growing in and fading up.
    pub(super) fn arrive(&mut self, hwnd: isize, asked: Instant) {
        let to = wm::visible(hwnd).filter(|_| self.on.arrive && may_fly(hwnd) && !wm::iconic(hwnd) && !hide::is_frame(hwnd));
        let to = to.filter(|&to| wm::screen_of(hwnd).is_some_and(|(_, screen, _)| !wm::full_screen(hwnd, to, screen)));
        let limit = self.settings.switch_ms as u64 + HIDE_SPARE_MS;
        let hidden = match (to, self.gpu.as_ref(), self.hider.as_mut()) {
            (Some(_), Some(_), Some(hider)) if !self.sh.shifts.iter().any(|m| m.shift.hwnd == hwnd) => hider.hide(hwnd, How::Suited, limit),
            _ => None,
        };
        nightsky_win::focus::bring_forward_now(hwnd);
        let (Some(to), Some(hidden), Some(gpu), Some(hider)) = (to, hidden, self.gpu.as_ref(), self.hider.as_mut()) else { return };
        let area = room(to, to, wm::scale_of(hwnd), super::flight::shadows_on(), screens_of(to, to));
        let Some(mut shift) = Shift::new(gpu, hwnd, Kind::Arrive, to, to, area, exactly(self.settings.switch_ms), None, false, true) else {
            hider.reveal(hidden);
            return;
        };
        shift.start(gpu);
        let first_ms = asked.elapsed().as_secs_f32() * 1000.0;
        self.sh.shifts.push(Moving { shift, hidden: Some(hidden), held_until: None, trigger: "nightsky", first_ms, picture: false, cloaked_again: 0 });
        self.sh.count += 1;
    }

    /// A window came back from minimized without Project Night Sky (its taskbar
    /// button, its app, Show desktop undone): it's hidden, and flies out of
    /// its icon, shown again as it lands.
    pub(super) fn restored_by_app(&mut self, hwnd: isize, at: Instant) {
        let Some(effect) = self.on.minimize else { return };
        if !may_fly(hwnd) || hide::is_frame(hwnd) || self.hider.is_none() || !self.sh.group_room(at) {
            return;
        }
        let limit = self.settings.minimize_ms as u64 + HIDE_SPARE_MS;
        let Some(hidden) = self.hider.as_mut().and_then(|h| h.hide(hwnd, How::Suited, limit)) else { return };
        let Some(mut flying) = self.launch(hwnd, effect, Way::In, true) else {
            if let Some(hider) = self.hider.as_mut() {
                hider.reveal(hidden);
            }
            return;
        };
        flying.then = Then::Reveal(Some(hidden));
        if let Some(gpu) = &self.gpu {
            flying.flight.start(gpu);
        }
        self.timings = (Some(at.elapsed().as_secs_f32() * 1000.0), None);
        self.flights.push(flying);
        self.flown += 1;
        self.publish();
    }

    /// One frame of each shift; one that lands shows its window again under
    /// its last frame, which stays up a moment.
    pub(super) fn tick_shifts(&mut self, now: Instant) {
        if self.sh.shifts.is_empty() {
            return;
        }
        let Some(gpu) = self.gpu.as_ref() else {
            // No graphics card any more: every window shows again.
            for mut m in self.sh.shifts.drain(..) {
                if let (Some(h), Some(hider)) = (m.hidden.take(), self.hider.as_mut()) {
                    hider.reveal(h);
                }
            }
            return;
        };
        let hider = &mut self.hider;
        let mut done = None;
        self.sh.shifts.retain_mut(|m| {
            if let Some(until) = m.held_until {
                return now < until;
            }
            if m.shift.draw(gpu, now) {
                return true;
            }
            let seen = wm::visible(m.shift.hwnd);
            let hold = match (m.hidden.take(), hider.as_mut()) {
                (Some(h), Some(hider)) => {
                    let hold = hold_for(&h);
                    hider.reveal(h);
                    hold
                }
                _ => Duration::ZERO,
            };
            m.held_until = Some(now + hold);
            let kind = match m.shift.kind {
                Kind::Morph => "morph",
                Kind::Rise => "rise",
                Kind::Arrive => "arrive",
                Kind::Out => "out of the dock",
            };
            #[cfg(test)]
            if std::env::var_os("NIGHTSKY_FLY_TRACE").is_some() {
                let slow: Vec<String> = m.shift.trace.iter().filter(|t| t[1] > 4.0).map(|t| format!("{:.0}ms:{:.1}=d{:.1}+p{:.1}+t{:.1} at {:.0}", t[0], t[1], t[2], t[3], t[4], t[5])).collect();
                let gaps: Vec<String> = m.shift.trace.windows(2).map(|w| format!("{:.1}", w[1][0] - w[0][0])).collect();
                println!("trace {}/{}: slow [{}]; gaps [{}]", kind, m.trigger, slow.join(" "), gaps.join(" "));
            }
            done = Some(Done { kind, trigger: m.trigger, first_ms: m.first_ms, frames: m.shift.frames, worst_ms: m.shift.worst_ms, picture: m.picture, off_px: seen.map_or(-1.0, |s| off(m.shift.last, s)), worst_at: m.shift.worst_at, worst_parts: m.shift.worst_parts, stages: m.shift.stages, skipped: m.shift.overlay.skipped.get(), own_ms: m.shift.worst_own_ms });
            true
        });
        // Past a deadline (a stall): shown again whatever.
        if let Some(hider) = &self.hider {
            hider.overdue();
        }
        if let Some(done) = done {
            self.sh.done = Some(done);
            self.publish();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(hwnd: isize) -> Event {
        Event { what: Happened::Moved, hwnd, at: Instant::now() }
    }

    #[test]
    fn a_window_s_moves_heard_twice_count_once() {
        let shown = Event { what: Happened::Shown, hwnd: 7, at: Instant::now() };
        let out = once_each(vec![moved(5), moved(5), shown, moved(6), moved(5)]);
        assert_eq!(out.iter().map(|e| (e.what, e.hwnd)).collect::<Vec<_>>(), vec![(Happened::Moved, 5), (Happened::Shown, 7), (Happened::Moved, 6)]);
    }

    #[test]
    fn show_desktop_flies_eight_and_the_rest_go_at_once() {
        let mut sh = Shifting::default();
        let t = Instant::now();
        let flying = (0..12).filter(|i| sh.group_room(t + Duration::from_millis(*i * 5))).count();
        assert_eq!(flying, GROUP_FLIGHTS);
        assert!(sh.group_room(t + Duration::from_millis(600)), "a group later is a new group");
    }

    #[test]
    fn the_last_frame_is_measured_against_the_window() {
        assert_eq!(off([10.0, 20.0, 110.0, 220.0], Rect::new(10, 20, 110, 220)), 0.0);
        assert_eq!(off([10.0, 20.0, 113.5, 220.0], Rect::new(10, 20, 110, 220)), 3.5);
    }

    #[test]
    fn a_launch_is_kept_six_seconds() {
        let mut sh = Shifting::default();
        let t = Instant::now();
        sh.launched("c:\\made\\up.exe".into(), Some("c:\\made\\up.exe".into()), t);
        sh.launched("c:\\made\\up.exe".into(), None, t + Duration::from_secs(1));
        assert_eq!(sh.launches.len(), 1, "the same icon again replaces it");
        sh.launched("other".into(), None, t + Duration::from_secs(8));
        assert_eq!(sh.launches.len(), 1, "an old one goes");
    }
}
