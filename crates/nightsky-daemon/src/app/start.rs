//! Project Night Sky's own Start, on the app's side: which screen it opens on, making
//! Project Night Sky the app Windows lets take the keyboard, answering what's typed,
//! running what's chosen, and the side data.
//!
//! The search runs here, on the UI thread: an index of a few thousand things
//! answers a key in well under a millisecond. What is slow to read (the shell's
//! app list, Steam's folders, jump lists) is read on a worker when Start opens
//! and kept for ten minutes; windows and desktops are read on each open.
//! Running a result goes the ways Project Night Sky already has: `Job::Launch`,
//! `Job::Open`, an action, the switcher's way of bringing a window forward.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use nightsky_engine::{Action, DesktopOp};
use nightsky_search::{Hit, Index, Uses};
use nightsky_win::{input, window};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::actions::Ran;
use super::start_sources::{self as sources, Fresh, Run, Slow, Spot};
use super::switcher::VK_ALT;
use super::work::{Job, Said};
use super::{App, TIMER_START, channel};
use crate::island::{DockShow, PanelKind, Show, StartCommand, StartData, StartRow, StartSection, StartShow, StartSource};
use crate::log;

/// The slow sources are read again after this long.
const SLOW_FOR: Duration = Duration::from_secs(10 * 60);
/// A run that asks first waits this long for Enter again.
const ARMED_FOR: Duration = Duration::from_secs(5);
/// The side data goes to the island at most this often.
const DATA_EVERY: Duration = Duration::from_secs(1);
/// How many events and notifications the sides list.
const EVENTS: usize = 4;
const NOTICES: usize = 4;
/// Recent files for Today.
const RECENT_SHOWN: usize = 4;

/// What the worker read last, until the app takes it.
static READ: Mutex<Option<Slow>> = Mutex::new(None);

/// Start's search and side data, kept between opens.
#[derive(Default)]
pub(super) struct StartPage {
    pub(super) open: bool,
    index: Option<Index>,
    slow: Slow,
    /// When the slow sources were last asked for, and whether that's under way.
    slow_at: Option<Instant>,
    reading: std::sync::Arc<AtomicBool>,
    fresh: Fresh,
    spots: Vec<Spot>,
    pub(super) uses: Option<Uses>,
    /// The line last answered, and what was found for it.
    pub(super) found: Option<(String, Vec<Hit>)>,
    /// A run that asks first, waiting for Enter again: its target, and since when.
    armed: Option<(String, Instant)>,
    feed: Feed,
    /// Apps' names found, by what they're known by: a program's is read from
    /// its file, too slow to read every second. Only names found are kept.
    names: std::collections::HashMap<String, String>,
    /// The hook's time for the last Win key alone answered.
    win_key_at: Option<u32>,
    /// The last Win press that opened or closed Start, for the checks after it.
    win_press: Option<WinPress>,
    /// Windows' Start came up unheard, and wasn't yet in front to close:
    /// the guard's looks after try again.
    unheard: Option<Unheard>,
    /// Downloads' newest files, watched while Start is open.
    downloads: super::downloads::Downloads,
    /// The clipboard history's last texts, read as Start opens with its switch
    /// on, and what was pinned.
    clips: super::clips::Clips,
    /// Files on the drives, and a typed path's folder.
    pub(super) files: super::start_files::Files,
}

/// A Win press that opened or closed Project Night Sky's Start, as it was then.
#[derive(Clone, Copy, Debug)]
pub(super) struct WinPress {
    /// The hook's time for Win coming up.
    time: u32,
    /// It only opened (Windows' own Start was in front): else it toggled.
    only_open: bool,
    /// The window in front as it came, and whether its program runs as
    /// administrator (one that won't show its token counts as one).
    front: Option<isize>,
    elevated: bool,
    /// Windows' Start was seen showing after it.
    seen: bool,
    /// The look after it was asked for again once, after an Esc.
    again: bool,
}

/// Windows' own Start, come to the front with no Win press heard, as it was then.
#[derive(Clone, Copy, Debug)]
pub(super) struct Unheard {
    /// Its screen, where Project Night Sky's opens in its place.
    screen: Option<isize>,
    /// The window in front as it came (Windows' Start, or what had the
    /// keyboard before it), and when the hook last heard a Win key (ms ago).
    front: Option<isize>,
    heard: Option<u64>,
}

/// The side data on its way to the island: on open, then on change, at
/// most once a second.
#[derive(Default)]
pub(super) struct Feed {
    sent: Option<StartData>,
    at: Option<Instant>,
}

impl Feed {
    /// What to send now, if anything: everything on opening; afterwards only
    /// what changed, and not within a second of the last.
    pub(super) fn offer(&mut self, data: StartData, now: Instant, opening: bool) -> Option<StartData> {
        if !opening && (self.sent.as_ref() == Some(&data) || self.at.is_some_and(|at| now < at + DATA_EVERY)) {
            return None;
        }
        self.sent = Some(data.clone());
        self.at = Some(now);
        Some(data)
    }
}

impl App {
    /// Opens Start (or closes it, with `toggle`, when it's open) on `screen`,
    /// or on the screen of the window in front.
    pub(super) fn start(&mut self, source: StartSource, screen: Option<isize>, toggle: bool) {
        let screen = screen.unwrap_or_else(|| window::front().map_or_else(nightsky_win::window::main_screen, window::monitor_of));
        // Windows lets only the app that last had input change the window in
        // front. A click on the dock was ours; anything else first presses a key
        // nothing uses, with Alt round it, as Alt+Tab's switch does.
        if source != StartSource::Dock {
            let _ = input::key_down(VK_ALT);
            let _ = input::combo(&[0xE8]);
            let _ = input::key_up(VK_ALT);
        }
        self.island.show(Show::Start(if toggle { StartShow::Toggle { screen, source } } else { StartShow::Open { screen, source } }));
        self.start_opened();
    }

    /// The Win key alone, with its switch on: Start opens on the screen of
    /// the window in front, taking the keyboard as the dial's does, or closes
    /// if it's open, as Windows' Start does. `time` is the hook's for Win
    /// coming up: with Night Sky Keys, both hooks may tell of the same press.
    pub(super) fn on_win_key(&mut self, from: usize, time: u32) {
        // Switched off a moment ago, with the press already on its way.
        if !win_key_on(self.engine.config()) || shell_told_again(from, self.start_page.win_key_at, time) || !new_press(&mut self.start_page.win_key_at, time) {
            return;
        }
        let search = from & nightsky_win::alt_tab::SEARCH != 0;
        if from & nightsky_win::alt_tab::FROM_HELPER != 0 {
            log::info(if search { "Win+S opens Start, through Night Sky Keys" } else { "the Win key opens Start, through Night Sky Keys" });
        }
        self.start_guarded(time, opens_only(from), None);
    }

    /// Opens Project Night Sky's Start (or, unless `only_open`, closes it) for a press
    /// at `time` (the hook's), on `screen` or the screen of the window in
    /// front; then, twice, the guard looks for Windows' own Start showing as
    /// well ([`Self::win_guard`]).
    fn start_guarded(&mut self, time: u32, only_open: bool, screen: Option<isize>) {
        let front = window::front();
        let elevated = front.is_some_and(window::above_us);
        self.start_page.unheard = None;
        self.start_page.win_press = Some(WinPress { time, only_open, front, elevated, seen: false, again: false });
        self.start(StartSource::Key, screen, !only_open);
        // Taken at the shell, Windows' own Start never comes up: nothing to
        // guard against. The guard is the hook's fallback.
        if nightsky_win::shell_start::live() {
            return;
        }
        // SAFETY: timers on our own window.
        unsafe {
            SetTimer(Some(self.hwnd), super::TIMER_WIN_GUARD, 150, None);
            SetTimer(Some(self.hwnd), super::TIMER_WIN_GUARD_LATE, 500, None);
        }
    }

    /// `after` ms after a Win press opened or closed Project Night Sky's Start, the
    /// guard ([`nightsky_win::alt_tab::guard_windows_start`]): if Windows' own
    /// Start shows and is in front, one Esc closes it, and a look after
    /// puts Project Night Sky's (if it's open) in front again. Whatever it found is
    /// logged in one line with the press's evidence.
    pub(super) fn win_guard(&mut self, after: u32) {
        use nightsky_win::alt_tab::Guarded;
        if let Some(unheard) = self.start_page.unheard {
            let did = nightsky_win::alt_tab::guard_windows_start(None, &mut false);
            self.replace_unheard(did, unheard, after);
            return;
        }
        let Some(mut press) = self.start_page.win_press else { return };
        let ours = ours_shown();
        let did = nightsky_win::alt_tab::guard_windows_start(ours, &mut press.seen);
        // An Esc at the last look, or Windows' Start up behind: one more look.
        if matches!(did, Guarded::EscSent | Guarded::ShowsBehind) && after >= 500 && !press.again {
            press.again = true;
            // SAFETY: a timer on our own window.
            unsafe { SetTimer(Some(self.hwnd), super::TIMER_WIN_GUARD_LATE, 300, None) };
        }
        self.start_page.win_press = Some(press);
        if did == Guarded::Clear {
            return;
        }
        let timeline: Vec<String> = nightsky_win::alt_tab::win_timeline().iter().rev().take(8).rev().map(ToString::to_string).collect();
        log::warn(format!(
            "the Win key: {after} ms after a press {} Project Night Sky's (Win up at {}{}): {}; Project Night Sky's {}; window in front at the press {:?}, elevated: {}; pump {} ms old now; hook heard: {}",
            if press.only_open { "that only opened" } else { "that opened or closed" },
            press.time,
            if press.only_open { ", Windows' Start in front as it began" } else { "" },
            match did {
                Guarded::EscSent => "Windows' Start showed in front, one Esc sent to it",
                Guarded::ShowsBehind => "Windows' Start showed, not in front: nothing sent",
                Guarded::Refronted => "Windows' Start gone, Project Night Sky's put in front again",
                Guarded::Clear => "",
            },
            if ours.is_some() { "open" } else { "closed" },
            press.front,
            press.elevated,
            nightsky_win::alt_tab::pump_age_ms(),
            timeline.join("; "),
        ));
    }

    /// Windows' own Start (or its search) came to the front. With the switch
    /// on, a Win press should have been heard. If none was in 2 s (the hook
    /// was blind: an administrator's window in front, or a hook Windows had
    /// dropped; or Ctrl+Esc), and no program sent a Win key, it's closed with
    /// one Esc while it's in front, and Project Night Sky's opens on its screen in its
    /// place, with the guard after it as for a press. At most once in 1.5 s,
    /// and never just after Project Night Sky's own guard sent it an Esc
    /// ([`nightsky_win::alt_tab::replace_unheard`]). Not showing in front yet
    /// as it comes, it's looked at again 150 and 500 ms after. One line is
    /// logged.
    pub(super) fn windows_start_came(&mut self) {
        // With the shell path live, Windows' Start opens only when Project Night Sky
        // passes it on (a game, paused) or Windows opens it itself (a click):
        // it's meant, and stays.
        if !win_key_on(self.engine.config()) || nightsky_win::shell_start::live() {
            return;
        }
        // Windows' Start is in front now: its screen, before the Esc.
        let front = window::front();
        let unheard = Unheard { screen: front.map(window::monitor_of), front, heard: nightsky_win::alt_tab::win_heard_ago() };
        let Ok(did) = nightsky_win::alt_tab::replace_unheard() else { return };
        self.replace_unheard(did, unheard, 0);
    }

    /// What the guard did, `after` ms after Windows' Start came up unheard:
    /// with the Esc sent, Project Night Sky's opens in its place; not yet in front,
    /// it's looked at again, up to 500 ms after.
    fn replace_unheard(&mut self, did: nightsky_win::alt_tab::Guarded, unheard: Unheard, after: u32) {
        use nightsky_win::alt_tab::Guarded;
        let said = match did {
            Guarded::EscSent => {
                self.start_guarded(0, true, unheard.screen);
                "one Esc closed it, Project Night Sky's opened"
            }
            _ if after < 500 => {
                self.start_page.unheard = Some(unheard);
                if after == 0 {
                    // SAFETY: timers on our own window.
                    unsafe {
                        SetTimer(Some(self.hwnd), super::TIMER_WIN_GUARD, 150, None);
                        SetTimer(Some(self.hwnd), super::TIMER_WIN_GUARD_LATE, 500, None);
                    }
                }
                return;
            }
            Guarded::ShowsBehind => "it showed, but not in front: nothing sent",
            // Gone by itself.
            _ => {
                self.start_page.unheard = None;
                return;
            }
        };
        self.start_page.unheard = None;
        log::warn(format!(
            "Windows' Start came up with no Win press heard by Project Night Sky's hook in 2 s (last {}): {after} ms after, {said}; window in front as it came {:?}; pump {} ms old",
            unheard.heard.map_or("never".to_string(), |ms| format!("{ms} ms ago")),
            unheard.front,
            nightsky_win::alt_tab::pump_age_ms(),
        ));
    }

    /// Takes the Win key alone for Start, or gives it back to Windows, to
    /// match the settings. At once, with no restart.
    pub(super) fn sync_win_key(&self) {
        let on = win_key_on(self.engine.config());
        nightsky_win::alt_tab::set_win(on, self.hwnd.0 as isize);
        // At the shell too: explorer's Start hotkeys come to this window
        // whatever is in front ([`nightsky_win::shell_start`]). Without the DLL,
        // or if it can't attach, the hook above does it alone.
        let dll = std::env::current_exe().map(|exe| exe.with_file_name(nightsky_win::shell_start::DLL_NAME)).unwrap_or_default();
        nightsky_win::shell_start::set(shell_on(self.engine.config()), self.hwnd.0 as isize, &dll, &crate::paths::log_file().with_file_name("nightsky-shell.log"));
        self.sync_shell_pass();
        self.sync_shell_groups();
    }

    /// What's taken from explorer with Start ([`shell_groups`]). Project Night Sky
    /// registers them itself, so they come whatever window is in front.
    pub(super) fn sync_shell_groups(&self) {
        nightsky_win::shell_start::set_groups(shell_groups(self.engine.config()));
    }

    /// Win+N, taken from explorer: the dock's clock panel (calendar and
    /// notifications) opens over the clock, or closes if it's open, in
    /// place of Windows' notification centre.
    pub(super) fn on_win_n(&mut self) {
        // Switched off a moment ago, with the press already on its way.
        if !win_key_on(self.engine.config()) || shell_groups(self.engine.config()) & nightsky_win::shell_start::WANT_NOTIFY == 0 {
            return;
        }
        self.island.show(Show::Dock(DockShow::Toggle(PanelKind::Calendar)));
    }

    /// Start at the shell goes to Windows while a game is busy or Project Night Sky
    /// is paused, as the hook's does. Win+A goes with it.
    pub(super) fn sync_shell_pass(&self) {
        nightsky_win::shell_start::set_pass(crate::fullscreen::game(nightsky_win::window::front()) || self.paused());
        self.sync_quick_key();
        self.sync_wall_key();
        self.sync_clips_key();
    }

    /// Win+A is Project Night Sky's Quick Settings, or Windows' again: taken by the
    /// keyboard hooks, as ShellHost's hotkey can't be taken at the shell.
    /// A game gives it back in the hook itself.
    pub(super) fn sync_quick_key(&self) {
        nightsky_win::alt_tab::set_quick(quick_key_on(self.engine.config(), self.paused()), self.hwnd.0 as isize);
    }

    /// Win+A: Quick Settings opens over the dock's system icons, or closes
    /// if it's open, in place of Windows'. Both hooks may tell one press
    /// (Project Night Sky's and `nightsky-keys`): the second, with the same key time,
    /// is dropped.
    pub(super) fn on_win_a(&mut self, time: u32) {
        use std::sync::atomic::{AtomicU32, Ordering};
        static LAST: AtomicU32 = AtomicU32::new(0);
        if !quick_key_on(self.engine.config(), self.paused()) || (time != 0 && LAST.swap(time, Ordering::Relaxed) == time) {
            return;
        }
        self.island.show(Show::Dock(DockShow::Toggle(PanelKind::Quick)));
    }

    pub(super) fn close_start(&self) {
        self.island.show(Show::Start(StartShow::Close));
    }

    /// Start is up: what it finds is made ready, and the sides are filled.
    /// The sheet doesn't wait for any of it.
    fn start_opened(&mut self) {
        let dial = self.uses_dial();
        let page = &mut self.start_page;
        page.open = true;
        page.found = None;
        page.armed = None;
        if page.uses.is_none() {
            page.uses = Some(sources::load_uses());
        }
        // Without a dial, nothing about one is found.
        if page.spots.is_empty() || page.spots.iter().any(|s| s.dial) != dial {
            page.spots = sources::spots();
            page.spots.retain(|s| dial || !s.dial);
        }
        self.start_fresh();
        self.start_read_slow();
        self.freshen_files();
        self.start_reader(true);
        self.start_query(String::new());
        self.start_data(true);
        // SAFETY: a timer on our own window.
        unsafe { SetTimer(Some(self.hwnd), TIMER_START, 1000, None) };
    }

    /// What Start said: a line to answer, a row to run, a link, or that it closed.
    pub(super) fn on_start(&mut self, command: StartCommand) {
        match command {
            StartCommand::Query(line) => self.start_query(line),
            StartCommand::Run { line, row, admin } => self.start_run(&line, row, admin),
            StartCommand::Open(link) => {
                let_go();
                self.work.send(Job::Open { target: link, args: None, said: Said::default() });
            }
            // A pin opens or comes forward as a click on the dock does, and keeps the keyboard.
            StartCommand::Pin(key) => {
                let_go();
                self.start_pin(&key);
                self.island.show(Show::Start(StartShow::Done));
            }
            StartCommand::PinAdmin(key) => match self.pin_open(&key) {
                Some(open) => self.start_admin(open),
                None => self.island.show(Show::Failed { label: "Run as administrator".into(), reason: "That pin has gone".into() }),
            },
            StartCommand::Folder { line, row } => match self.start_path(&line, row) {
                Some(path) => {
                    let_go();
                    nightsky_win::shell::show_in_folder(&path);
                }
                None => self.island.show(Show::Failed { label: "Open file location".into(), reason: "It has no file location".into() }),
            },
            StartCommand::InFiles { line, row, inside } => match self.start_path(&line, row) {
                Some(path) => self.start_in_files(&path, !inside),
                None => self.island.show(Show::Failed { label: "Night Sky Files".into(), reason: "It has no file location".into() }),
            },
            StartCommand::CopyPath { line, row } => match self.start_path(&line, row) {
                Some(path) => self.start_copy(&path, "Copied the path"),
                None => self.island.show(Show::Failed { label: "Copy path".into(), reason: "It has no path".into() }),
            },
            StartCommand::PinRow { line, row } => {
                let Some(hit) = self.start_hit(&line, row) else { return };
                match sources::run_of(&hit, false, &self.start_page.spots) {
                    Some(Run::Launch(open)) => {
                        let label = if self.pin_from_start(&hit.title, &open) { format!("{} is on the dock", hit.title) } else { format!("{} was on the dock", hit.title) };
                        self.island.show(Show::Did { icon: "pin".into(), label });
                    }
                    _ => self.island.show(Show::Failed { label: "Pin to dock".into(), reason: "Only an app goes on the dock".into() }),
                }
            }
            StartCommand::Copy(words) => self.start_copy(&words, "Copied the link"),
            StartCommand::Volume(by) => {
                let Some(audio) = self.sound.audio.as_ref() else { return };
                let level = audio.master().map(|(l, _)| l).unwrap_or(0.0);
                let to = (level + f32::from(by) / 100.0).clamp(0.0, 1.0);
                if audio.set_master(to).is_err() {
                    self.island.show(Show::Failed { label: "Volume".into(), reason: "The sound didn't answer".into() });
                }
                self.start_data(false);
            }
            StartCommand::Output(next) => {
                let outputs = self.sound.audio.as_ref().and_then(|a| a.outputs().ok()).unwrap_or_default();
                let playing: Vec<bool> = outputs.iter().map(|o| o.default).collect();
                match output_step(&playing, next).and_then(|at| outputs.get(at)) {
                    Some(o) => {
                        if let Ran::Failed(why) = self.run(Action::Output(o.id.clone()), None) {
                            self.island.show(Show::Failed { label: "Output".into(), reason: why });
                        }
                    }
                    _ => self.island.show(Show::Failed { label: "Output".into(), reason: "There's only the one output".into() }),
                }
                self.start_data(false);
            }
            StartCommand::Focus(minutes) => {
                self.set_focus(minutes);
                self.start_data(false);
            }
            // The last player goes on: its own session plays, or, with
            // that gone, its app opens. Never a media key or an app command.
            StartCommand::Resume => {
                let worker = &self.sound.worker;
                match worker.last_player() {
                    Some(last) if worker.has_session(&last.id) => worker.send(crate::media_worker::Job::Resume(last.id)),
                    Some(last) => match crate::media_worker::resume_target(&last.id) {
                        Some(target) => {
                            let_go();
                            self.work.send(Job::Open { target, args: None, said: Said::default() });
                        }
                        None => {
                            let app = if last.app.is_empty() { "The player".to_string() } else { last.app };
                            self.island.show(Show::Failed { label: "Resume".into(), reason: format!("{app} isn't open") });
                        }
                    },
                    None => {}
                }
                self.start_data(false);
            }
            StartCommand::Timer(minutes) => {
                if let Err(why) = self.start_timer(u32::from(minutes) * 60, None) {
                    self.island.show(Show::Failed { label: "Timer".into(), reason: why });
                }
                self.start_data(false);
            }
            StartCommand::Stopwatch => {
                let _ = self.clock(nightsky_engine::ClockOp::Stopwatch);
                self.start_data(false);
            }
            StartCommand::ShowFile(path) => {
                let_go();
                nightsky_win::shell::show_in_folder(&path);
            }
            StartCommand::ShowInFiles(path) => self.start_in_files(&path, true),
            StartCommand::FilePath(path) => self.start_copy(&path, "Copied the path"),
            StartCommand::Setting(route) => {
                let_go();
                self.open_settings_at(&route);
            },
            // Put away for good: kept on this PC, never in the user's config.
            StartCommand::CalendarHintOff => {
                hint_off_keep();
                self.start_data(false);
            }
            StartCommand::OpenDownloads => match nightsky_win::shell::downloads_folder() {
                Some(dir) => {
                    let_go();
                    self.work.send(Job::Open { target: dir.display().to_string(), args: None, said: Said::default() });
                }
                None => self.island.show(Show::Failed { label: "Open Downloads".into(), reason: "Windows didn't say where Downloads is".into() }),
            },
            StartCommand::ClipCopy(id) => self.start_clip(&id, false),
            StartCommand::ClipPaste(id) => self.start_clip(&id, true),
            StartCommand::ClipPin(id) => {
                self.start_page.clips.pin(&id);
                self.start_data(false);
            }
            StartCommand::Closed => {
                self.start_page.open = false;
                self.start_page.armed = None;
                self.start_reader(false);
                // SAFETY: our own window's timer.
                let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_START) };
                // What nothing typed finds now, for Start to keep: the next open
                // shows it from its first frame, before its own answer comes.
                self.start_query(String::new());
            }
        }
    }

    /// The hit at `row` of what was found for `line` (found again if the
    /// line has moved on).
    fn start_hit(&mut self, line: &str, row: usize) -> Option<Hit> {
        if self.start_page.found.as_ref().is_none_or(|(l, _)| l != line) {
            self.start_query(line.to_string());
        }
        self.start_page.found.as_ref().and_then(|(_, hits)| hits.get(row)).cloned()
    }

    /// Where that hit is on disk: a file, a folder, an app's shortcut or
    /// program. None for what has no place (a packaged app, a setting).
    fn start_path(&mut self, line: &str, row: usize) -> Option<String> {
        let hit = self.start_hit(line, row)?;
        match sources::run_of(&hit, false, &self.start_page.spots)? {
            Run::Launch(open) | Run::Open(open) if !open.to_lowercase().starts_with("shell:") && !open.contains("://") => Some(open),
            _ => None,
        }
    }

    /// Shows `path` in a window of Night Sky Files.
    fn start_in_files(&self, path: &str, select: bool) {
        if let Err(reason) = self.files_open(Some(path), select) {
            self.island.show(Show::Failed { label: "Night Sky Files".into(), reason });
        }
    }

    /// Runs `target` as administrator: Windows asks first, and nothing waits.
    fn start_admin(&self, target: String) {
        let island = self.island.clone();
        let _ = std::thread::Builder::new().name("nightsky-run-as-admin".into()).spawn(move || {
            if let Err(reason) = nightsky_win::shell::open_as_admin(&target) {
                island.show(Show::Failed { label: "Run as administrator".into(), reason });
            }
        });
    }

    /// `words` onto the clipboard, and Start says so.
    pub(super) fn start_copy(&self, words: &str, said: &str) {
        if nightsky_win::clipboard::set_text(words) {
            self.island.show(Show::Did { icon: "copy".into(), label: said.into() });
        } else {
            self.island.show(Show::Failed { label: "Copy".into(), reason: "The clipboard is busy".into() });
        }
    }


    /// What an app is called, from what a desktop or a window knows it by:
    /// a packaged app by its name in the Start menu, a program by its own;
    /// none when there's no name, never its path or a shell: name.
    fn start_app_name(&mut self, key: &str) -> Option<String> {
        if let Some(name) = self.start_page.names.get(key) {
            return Some(name.clone());
        }
        let found = match sources::app_known(key) {
            sources::AppKnown::Id(id) => self.app_named(id),
            sources::AppKnown::Program(path) => {
                let exe = std::path::Path::new(path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                Some(self.named(Some(path), &exe))
            }
            sources::AppKnown::Named(name) => Some(name.to_string()),
        };
        let name = sources::shown_name(found)?;
        self.start_page.names.insert(key.to_string(), name.clone());
        Some(name)
    }

    /// The names of a desktop's apps, each once, in its order.
    fn start_app_names(&mut self, keys: &[String]) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for key in keys {
            if let Some(name) = self.start_app_name(key).filter(|n| !names.contains(n)) {
                names.push(name);
            }
        }
        names
    }

    /// Windows and desktops, read now, and the index made again with them.
    fn start_fresh(&mut self) {
        let d = self.desktops_now();
        let desktops = d.list.iter().enumerate().map(|(i, x)| (x.title(i), self.start_app_names(&x.apps))).collect();
        let mut windows = sources::open_windows();
        for w in &mut windows {
            let key = match (&w.app_id, &w.path) {
                (Some(id), _) if id.contains('!') => format!(r"shell:AppsFolder\{id}"),
                (_, Some(path)) => path.clone(),
                _ => continue,
            };
            w.name = self.start_app_name(&key);
        }
        self.start_page.fresh = Fresh { windows, desktops, current: d.current };
        self.start_build();
    }

    fn start_build(&mut self) {
        let dial = self.uses_dial();
        let p = &mut self.start_page;
        let entries = sources::entries(&p.slow, &p.fresh, &p.spots, dial);
        let running = sources::running(&entries, &p.fresh.windows);
        let mut index = Index::build(entries);
        index.set_running(running.iter().map(String::as_str));
        index.set_uses(p.uses.get_or_insert_with(Uses::new), crate::now::unix());
        p.index = Some(index);
    }

    /// Reads the slow sources on a worker, when they're older than ten minutes.
    fn start_read_slow(&mut self) {
        let p = &mut self.start_page;
        if p.slow_at.is_some_and(|at| at.elapsed() < SLOW_FOR) || p.reading.swap(true, Ordering::AcqRel) {
            return;
        }
        p.slow_at = Some(Instant::now());
        let launch = self.engine.config().launch.clone();
        let now = crate::now::unix();
        let mut used: Vec<(String, f64)> = p.uses.as_ref().map(|u| u.iter().map(|(t, x)| (t.to_string(), x.score_at(now))).collect()).unwrap_or_default();
        used.sort_by(|a, b| b.1.total_cmp(&a.1));
        let used: Vec<String> = used.into_iter().map(|(t, _)| t).collect();
        let windows = p.fresh.windows.clone();
        let reading = p.reading.clone();
        let spawned = std::thread::Builder::new().name("nightsky-start-sources".into()).spawn(move || {
            let slow = sources::gather(&launch, &used, &windows);
            *READ.lock().unwrap_or_else(|p| p.into_inner()) = Some(slow);
            reading.store(false, Ordering::Release);
            channel::enqueue_start_read();
        });
        if spawned.is_err() {
            p.reading.store(false, Ordering::Release);
        }
    }

    /// The worker has read the slow sources: the index takes them, and an
    /// open Start answers its line again.
    pub(super) fn on_start_read(&mut self) {
        let Some(slow) = READ.lock().unwrap_or_else(|p| p.into_inner()).take() else { return };
        log::info(format!("Start: {} apps, {} games, {} recent files", slow.apps.len(), slow.games.len(), slow.recent.len()));
        self.start_page.slow = slow;
        self.start_build();
        if self.start_page.open {
            let line = self.start_page.found.as_ref().map_or_else(|| self.start_page.files.line().to_string(), |(l, _)| l.clone());
            self.start_query(line);
        }
    }

    /// Whether the last row searches the web (`[start] web_search`).
    fn start_web(&self) -> bool {
        self.engine.config().start.web_search
    }

    /// The side sections you've switched off under Start and files › Start's
    /// sides, and the weather while it's off altogether.
    fn start_hidden(&self) -> Vec<StartSection> {
        let mut off = hidden(&self.engine.config().start.sections);
        if !self.engine.config().island.weather && !off.contains(&StartSection::Weather) {
            off.push(StartSection::Weather);
        }
        off
    }

    /// Rows to draw for `hits`: the web line says where it searches.
    pub(super) fn start_rows(&self, hits: &[Hit]) -> Vec<StartRow> {
        let engine = engine_name(&self.engine.config().start.web_address);
        hits.iter().map(sources::row).map(|mut r| {
            if r.kind == nightsky_search::Kind::Web {
                r.subtitle = engine.clone();
            }
            r
        }).collect()
    }

    /// Answers `line` with its rows. Files join them when they're found
    /// ([`super::start_files`]), and a typed path's rows are its folder's.
    fn start_query(&mut self, line: String) {
        if self.start_page.files.ask_folder(&line) {
            self.start_page.found = None;
            self.start_page.armed = None;
            return;
        }
        let web = self.start_web();
        let p = &mut self.start_page;
        let index = p.index.get_or_insert_with(|| Index::build(Vec::new()));
        let hits = sources::query(index, p.uses.get_or_insert_with(Uses::new), &line, web, crate::now::unix());
        let hits = p.files.ask(&line, hits);
        let rows = self.start_rows(&hits);
        let p = &mut self.start_page;
        p.found = Some((line.clone(), hits));
        p.armed = None;
        self.island.show(Show::StartResults { line, rows });
    }

    /// Runs row `row` of what was found for `line`.
    pub(super) fn start_run(&mut self, line: &str, row: usize, admin: bool) {
        if self.start_page.found.as_ref().is_none_or(|(l, _)| l != line) {
            self.start_query(line.to_string());
        }
        if self.start_page.found.is_none() {
            // Its folder is still being listed.
            self.start_page.files.run_later(line, row, admin);
            return;
        }
        let Some(hit) = self.start_page.found.as_ref().and_then(|(_, hits)| hits.get(row)).cloned() else { return };
        // Restart, shut down and the like: Enter once more, soon, to go ahead.
        let armed = self.start_page.armed.as_ref().is_some_and(|(t, at)| *t == hit.target && at.elapsed() < ARMED_FOR);
        if sources::asks(&hit) && !armed {
            self.start_page.armed = Some((hit.target.clone(), Instant::now()));
            let hits = self.start_page.found.as_ref().map(|(_, h)| h.clone()).unwrap_or_default();
            let mut rows = self.start_rows(&hits);
            if let Some(r) = rows.get_mut(row) {
                r.subtitle = "Press Enter again to go ahead".into();
            }
            self.island.show(Show::StartResults { line: line.to_string(), rows });
            return;
        }
        self.start_page.armed = None;
        let Some(run) = sources::run_of(&hit, admin, &self.start_page.spots) else { return };
        if sources::counted(&hit) {
            let now = crate::now::unix();
            let p = &mut self.start_page;
            let uses = p.uses.get_or_insert_with(Uses::new);
            uses.record(&hit.target, now);
            uses.prune(now);
            sources::save_uses(uses);
            if let Some(index) = p.index.as_mut() {
                index.set_uses(uses, now);
            }
        }
        log::info(format!("Start ran a {:?}", hit.kind));
        match self.start_do(run, &hit.title) {
            Some(true) => self.island.show(Show::Start(StartShow::Done)),
            Some(false) => self.close_start(),
            None => {}
        }
    }

    /// Does what a result runs. True when what it brought forward keeps the
    /// keyboard; false when the keyboard goes back where it was; none when
    /// Start stays open (it needs more).
    fn start_do(&mut self, run: Run, title: &str) -> Option<bool> {
        let failed = |app: &Self, reason: String| app.island.show(Show::Failed { label: title.to_string(), reason });
        match run {
            Run::Launch(target) => {
                let_go();
                self.work.send(Job::Launch { target, said: Said::default() });
            }
            Run::Open(target) => {
                let_go();
                self.work.send(Job::Open { target, args: None, said: Said::default() });
            }
            Run::Admin(target) => self.start_admin(target),
            Run::Window(hwnd) => {
                if !self.bring_to_front(hwnd) {
                    failed(self, "That window has gone".into());
                }
            }
            Run::Action(action) => {
                let_go();
                if let Ran::Failed(why) = self.run(action, None) {
                    failed(self, why);
                }
            }
            Run::Focus(minutes) => self.set_focus(minutes),
            Run::Timer { seconds, name } => {
                if let Err(why) = self.start_timer(seconds, name.as_deref()) {
                    failed(self, why);
                }
            }
            Run::Volume(level) => {
                let set = self.sound.audio.as_ref().is_some_and(|a| a.set_master(f32::from(level) / 100.0).is_ok());
                if set {
                    self.island.show(Show::Did { icon: "volume".into(), label: format!("Volume {level}%") });
                } else {
                    failed(self, "The sound didn't answer".into());
                }
            }
            Run::Output(name) => match self.output_named(&name) {
                Some(id) => {
                    if let Ran::Failed(why) = self.run(Action::Output(id), None) {
                        failed(self, why);
                    }
                }
                None => failed(self, format!("No sound output called {name}")),
            },
            Run::Desktop(name) => match desktop_named(&self.desktops_now(), &name) {
                Some(i) => {
                    if let Ran::Failed(why) = self.run(Action::Desktop(DesktopOp::Go(i)), None) {
                        failed(self, why);
                    }
                }
                None => failed(self, format!("No desktop called {name}")),
            },
            Run::Setting(route) => {
                let_go();
                self.open_settings_at(&route);
            },
            Run::Web(words) => match self.engine.config().start.web_search_url(&words) {
                Some(address) => {
                    let_go();
                    self.work.send(Job::Open { target: address, args: None, said: Said::default() });
                }
                None => failed(self, "Web search is off in Settings".into()),
            },
            Run::Copy(value) => {
                if nightsky_win::clipboard::set_text(&value) {
                    self.island.show(Show::Did { icon: "copy".into(), label: format!("Copied {value}") });
                } else {
                    failed(self, "The clipboard is busy".into());
                }
                return Some(false);
            }
            Run::Ask(_) => return None,
        }
        Some(true)
    }

    /// The sound output whose name is like `name`.
    fn output_named(&self, name: &str) -> Option<String> {
        let wanted = nightsky_search::normalise(name);
        let outputs = self.sound.audio.as_ref()?.outputs().ok()?;
        let named = |exact: bool| outputs.iter().find(|o| if exact { nightsky_search::normalise(&o.name) == wanted } else { nightsky_search::normalise(&o.name).contains(&wanted) });
        named(true).or_else(|| named(false)).map(|o| o.id.clone())
    }

    /// Once a second while Start is open: the side data, if it changed.
    pub(super) fn start_tick(&mut self) {
        if self.start_page.open {
            self.start_data(false);
        } else {
            // SAFETY: our own window's timer.
            let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_START) };
        }
    }

    /// The system reader (notices, power, the network, Bluetooth) for Start:
    /// asked for a full read as it opens; with the dock off it runs only while
    /// Start is open.
    fn start_reader(&mut self, open: bool) {
        // Downloads too, only while Start is open: where Windows says it
        // is now, so a moved folder is followed.
        match open {
            true => self.start_page.downloads.open(nightsky_win::shell::downloads_folder(), channel::enqueue_downloads),
            false => self.start_page.downloads.close(),
        }
        // The clipboard history, only with its switch on: off, it's never read.
        if open {
            let on = self.engine.config().start.clipboard;
            let _ = self.start_page.clips.open(on, nightsky_win::clipboard::history::read, channel::enqueue_clips);
        }
        let dock = self.engine.config().island.dock;
        match reader_for_start(dock, open, self.dock.system.is_some()) {
            Reader::Start => {
                // Its first read is a full one.
                self.dock.system = Some(nightsky_win::system::System::start(self.hwnd.0 as isize, super::WM_APP_SYSTEM));
                log::info("Start: the system reader runs while Start is open");
            }
            Reader::Refresh => {
                if let Some(system) = &self.dock.system {
                    system.refresh(false);
                }
            }
            Reader::Stop => self.dock.system = None,
            Reader::Leave => {}
        }
    }

    /// Something came or went in Downloads: an open Start shows it.
    pub(super) fn on_downloads_folder(&mut self) {
        if self.start_page.open {
            self.start_page.downloads.read();
            self.start_data(false);
        }
    }

    /// The clipboard history was read: only how it went is logged, and an
    /// open Start shows its texts. Turned off since, it's dropped unseen.
    pub(super) fn on_clips(&mut self, status: nightsky_win::clipboard::history::Status, items: Vec<nightsky_win::clipboard::history::Item>) {
        if !self.engine.config().start.clipboard {
            self.start_page.clips.forget();
            return;
        }
        if let Some(said) = self.start_page.clips.took(status, items) {
            log::info(format!("Start: clipboard history {}", said.name()));
        }
        if self.start_page.open {
            self.start_data(false);
        }
    }

    /// The clipboard history's text `id` back on the clipboard, on a worker
    /// (Windows' history answers in its own time); then, with `paste`, into
    /// the window in front once Start has gone. Island says how it went.
    fn start_clip(&mut self, id: &str, paste: bool) {
        let whole = self.start_page.clips.get(id).map(|i| i.text.clone()).filter(|t| t.chars().count() < nightsky_win::clipboard::history::MOST_CHARACTERS);
        let (id, island) = (id.to_string(), self.island.clone());
        if paste {
            self.close_start();
        }
        let _ = std::thread::Builder::new().name("nightsky-clipboard-copy".into()).stack_size(256 * 1024).spawn(move || {
            let copied = nightsky_win::clipboard::history::copy_back(&id) || whole.is_some_and(|t| nightsky_win::clipboard::set_text(&t));
            if !copied {
                island.show(Show::Failed { label: "Copy".into(), reason: "That copy has gone from the history".into() });
            } else if paste {
                if !paste_when_back() {
                    island.show(Show::Did { icon: "copy".into(), label: "Copied: paste it with Ctrl+V".into() });
                }
            } else {
                island.show(Show::Did { icon: "copy".into(), label: "Copied".into() });
            }
        });
    }

    /// The system reader has news: an open Start shows it (at most once a second).
    pub(super) fn start_system_news(&mut self) {
        if self.start_page.open {
            self.start_data(false);
        }
    }

    fn start_data(&mut self, opening: bool) {
        let data = self.start_data_now();
        if let Some(data) = self.start_page.feed.offer(data, Instant::now(), opening) {
            self.island.show(Show::StartData(Box::new(data)));
        }
    }

    /// What the sides show now, from what Project Night Sky already keeps. What plays
    /// and the weather the island adds itself: it already has them.
    fn start_data_now(&mut self) -> StartData {
        use crate::island::start_parts::{Desk, Dial, Event};
        let now = Instant::now();
        let mut d = StartData::default();
        let mut views = self.activity_views();
        for v in &mut views {
            // The time left as it reads now: the sheet draws it as it's given.
            if v.clock.is_some() {
                v.value = v.value_at(now);
            }
        }
        d.sort_activities(views);
        let desks = self.desktops_now();
        d.desktops = desks.list.iter().enumerate().map(|(i, x)| Desk { id: x.id.to_u128(), name: x.title(i), apps: self.start_app_names(&x.apps), current: i == desks.current }).collect();
        let (unix, offset) = (crate::now::unix() as i64, local_offset());
        let mut meetings = self.sources.meetings();
        meetings.retain(|m| m.end > unix && m.start < unix + 36 * 3600);
        meetings.sort_by_key(|m| m.start);
        meetings.truncate(EVENTS);
        // A meeting soon is an activity too: it's listed once, as the event.
        let listed: Vec<String> = meetings.iter().map(|m| super::sources::meeting_id(m.start, &m.title)).collect();
        d.drop_listed(&listed);
        d.events = meetings
            .into_iter()
            .map(|m| {
                let (at, when) = event_time(m.start, unix, offset);
                Event { at, title: m.title, when, join: m.link }
            })
            .collect();
        if let Some(system) = &self.dock.system {
            put_system(&mut d, system.status());
        }
        if let Some(a) = self.sound.audio.as_ref() {
            if let Ok((level, muted)) = a.master() {
                put_sound(&mut d, &a.outputs().unwrap_or_default(), level, muted);
            }
        }
        // A device's battery, as it last said when it connected.
        for b in &mut d.bluetooth {
            b.battery = self.audio.battery.get(&b.name).copied();
        }
        d.recent = sources::recent_files(&self.start_page.slow, RECENT_SHOWN);
        d.downloads = self.start_page.downloads.list(SystemTime::now());
        if self.engine.config().start.clipboard {
            use crate::island::start_parts::Clip;
            d.clips = self.start_page.clips.list().into_iter().map(|(i, pinned)| Clip { id: i.id.clone(), text: super::clips::one_line(&i.text), pinned }).collect();
        }
        let battery = Some(self.device.battery.load(Ordering::Acquire)).filter(|b| *b <= 100);
        // No calendar linked, and its row not put away: Today offers one.
        d.calendar_hint = self.engine.integrations().calendar.url.trim().is_empty() && !hint_off();
        d.dial = self.uses_dial().then(|| Dial { linked: self.device.connected.load(Ordering::Acquire), battery, profile: self.engine.profile_name().to_string() });
        d.pins = self.start_pins();
        // Today's focus and the length set last; the player heard last.
        let local = super::clocks::local_now();
        d.focus_today = self.clocks.log.today(local);
        d.focus_sessions = self.clocks.log.sessions(local);
        d.focus_last = self.clocks.log.last;
        d.last_player = self.sound.worker.last_player();
        d.hide(&self.start_hidden());
        d
    }
}

/// `%LOCALAPPDATA%\\Project Night Sky\\calendar-hint-off`: Today's "Link a calendar"
/// row was put away for good (it stays on this PC).
fn hint_off_file() -> std::path::PathBuf {
    crate::paths::log_file().with_file_name("calendar-hint-off")
}

fn hint_off() -> bool {
    hint_off_file().exists()
}

fn hint_off_keep() {
    let _ = std::fs::write(hint_off_file(), b"off\n");
}

/// What becomes of the system reader as Start opens or closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reader {
    /// It starts (its first read is a full one).
    Start,
    /// It reads everything again now.
    Refresh,
    /// It stops: only Start wanted it.
    Stop,
    Leave,
}

/// The system reader as Start opens (`open`) or closes, with the dock on
/// or off and the reader running or not. The dock keeps its own running.
fn reader_for_start(dock: bool, open: bool, running: bool) -> Reader {
    match (open, running) {
        (true, false) => Reader::Start,
        (true, true) => Reader::Refresh,
        (false, true) if !dock => Reader::Stop,
        (false, _) => Reader::Leave,
    }
}

/// What the system reader read, into the sides: notices, power, the network
/// and Bluetooth.
fn put_system(d: &mut StartData, system: nightsky_win::system::Status) {
    use crate::island::start_parts::{BtDevice, Network, Notice, Power};
    let offset = local_offset();
    d.notices = system
        .notes
        .unwrap_or_default()
        .into_iter()
        .take(NOTICES)
        .map(|n| {
            let body = [n.text.as_str(), n.more.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
            let at = n.at.map(|s| event_time(s, s, offset).0).unwrap_or_default();
            Notice { id: n.id, app: n.app, text: if n.text.is_empty() { n.title.clone() } else { n.text }, title: n.title, body, at }
        })
        .collect();
    d.power = system.battery.map(|(percent, charging)| Power { percent, charging, minutes: system.battery_left.map(|s| s / 60) });
    d.network = match (system.wired, system.network) {
        (true, _) => Some(Network { name: "Wired".into(), bars: 4 }),
        (false, Some((name, signal))) => Some(Network { name, bars: bars(signal) }),
        _ => None,
    };
    d.bluetooth = system.paired.into_iter().filter(|p| p.connected).map(|p| BtDevice { name: p.name, battery: None }).collect();
}

/// The sound into the sides: the level, and the outputs by name with the
/// one playing.
fn put_sound(d: &mut StartData, outputs: &[nightsky_win::audio::Output], level: f32, muted: bool) {
    use crate::island::start_parts::Sound;
    let output = outputs.iter().find(|o| o.default).map(|o| o.name.clone()).unwrap_or_default();
    d.sound = Some(Sound { percent: (level * 100.0).round().clamp(0.0, 100.0) as u8, muted, output });
    d.outputs = outputs.iter().map(|o| o.name.clone()).collect();
}

/// The output after the one playing (`next`), or the one before, among
/// outputs where `playing` marks the one that plays; none with only one.
fn output_step(playing: &[bool], next: bool) -> Option<usize> {
    let n = playing.len();
    if n < 2 {
        return None;
    }
    let at = playing.iter().position(|p| *p).unwrap_or(0);
    Some(if next { (at + 1) % n } else { (at + n - 1) % n })
}

/// The desktop whose name is like `name`: by its name, else one that starts
/// with it; 0-based.
fn desktop_named(d: &nightsky_win::desktops::Desktops, name: &str) -> Option<u8> {
    let wanted = nightsky_search::normalise(name);
    let titles: Vec<String> = d.list.iter().enumerate().map(|(i, x)| nightsky_search::normalise(&x.title(i))).collect();
    let at = titles.iter().position(|t| *t == wanted).or_else(|| titles.iter().position(|t| t.starts_with(&wanted)))?;
    u8::try_from(at).ok()
}

/// The side sections switched off in `[start] sections`.
fn hidden(s: &nightsky_engine::StartSections) -> Vec<StartSection> {
    use StartSection::*;
    let shown = [(s.needs_you, Needs), (s.timers, Timers), (s.now_playing, Playing), (s.copies, Running), (s.desktops, Desktops), (s.events, Events), (s.notices, Notices), (s.system, System), (s.dial, Dial), (s.weather, Weather)];
    shown.into_iter().filter(|(on, _)| !on).map(|(_, section)| section).collect()
}

/// Where the web line searches, as its row says it: "bing.com".
fn engine_name(address: &str) -> String {
    let rest = address.trim().strip_prefix("https://").or_else(|| address.trim().strip_prefix("http://"));
    let host = rest.and_then(|r| r.split(['/', '?', '#']).next()).filter(|h| !h.is_empty()).unwrap_or("www.bing.com");
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

/// Wi-Fi signal (0 to 100) as bars, 0 to 4.
fn bars(signal: u32) -> u8 {
    (signal.min(100).div_ceil(25)) as u8
}

/// How far local time is ahead of UTC, in seconds, now.
pub(super) fn local_offset() -> i64 {
    use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
    // SAFETY: both fill local structs.
    let (local, utc) = unsafe { (GetLocalTime(), GetSystemTime()) };
    let secs = |t: &windows::Win32::Foundation::SYSTEMTIME| days(i64::from(t.wYear), i64::from(t.wMonth), i64::from(t.wDay)) * 86_400 + i64::from(t.wHour) * 3600 + i64::from(t.wMinute) * 60;
    secs(&local) - secs(&utc)
}

/// Days since 1970 of a date (the civil calendar).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// An event's time ("16:30") and how soon it is ("in 1 h 20 min", "now",
/// "tonight", "tomorrow"), from seconds since 1970 and the local offset.
pub(super) fn event_time(start: i64, now: i64, offset: i64) -> (String, String) {
    let local = start + offset;
    let at = format!("{:02}:{:02}", local.rem_euclid(86_400) / 3600, local.rem_euclid(3600) / 60);
    let (day, today) = (local.div_euclid(86_400), (now + offset).div_euclid(86_400));
    let minutes = (start - now + 59) / 60;
    let when = if start <= now {
        "now".to_string()
    } else if minutes < 60 {
        format!("in {minutes} min")
    } else if minutes < 6 * 60 {
        match minutes % 60 {
            0 => format!("in {} h", minutes / 60),
            m => format!("in {} h {m} min", minutes / 60),
        }
    } else if day == today {
        if local.rem_euclid(86_400) >= 18 * 3600 { "tonight".into() } else { "today".into() }
    } else if day == today + 1 {
        "tomorrow".into()
    } else {
        "later".into()
    };
    (at, when)
}

/// Whether the Win key alone is Project Night Sky's: its switch is on, and the island,
/// which Start stands in, is on to show it. Otherwise it's Windows', and so it
/// is while a screen reader runs, which couldn't read this Start.
pub(super) fn win_key_on(config: &nightsky_engine::Config) -> bool {
    config.start.win_key && config.island.enabled && !nightsky_win::input::screen_reader()
}

/// Whether the DLL that takes the Windows key goes into explorer: Start on that
/// key, and its part in there not switched off.
pub(super) fn shell_on(config: &nightsky_engine::Config) -> bool {
    win_key_on(config) && config.start.in_explorer
}

/// What's taken from explorer with Start: Win+S, which opens Project Night Sky's
/// ready to search; Win and a number while the dock stands in for the
/// taskbar; and Win+N, with its switch on, while there's a dock whose clock
/// opens the panel. Win+A isn't explorer's to take: the hook takes it
/// ([`quick_key_on`]).
pub(super) fn shell_groups(config: &nightsky_engine::Config) -> u32 {
    use nightsky_win::shell_start::{WANT_NOTIFY, WANT_NUMBERS, WANT_SEARCH};
    let island = &config.island;
    let numbers = if island.dock && !island.dock_keeps_taskbar { WANT_NUMBERS } else { 0 };
    let notify = if island.dock && config.start.win_n { WANT_NOTIFY } else { 0 };
    WANT_SEARCH | numbers | notify
}

/// Whether Win+A opens Project Night Sky's Quick Settings: its switch on, the island
/// and the dock there to open it over, and Project Night Sky not paused.
pub(super) fn quick_key_on(config: &nightsky_engine::Config, paused: bool) -> bool {
    config.start.win_a && config.island.enabled && config.island.dock && !paused && !nightsky_win::input::screen_reader()
}

/// Project Night Sky's Start window, if it's showing.
fn ours_shown() -> Option<isize> {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IsWindowVisible};
    // SAFETY: looks for our own window; a missing one only fails.
    unsafe { FindWindowW(windows::core::w!("NightSky-start"), None) }.ok().filter(|h| unsafe { IsWindowVisible(*h) }.as_bool()).map(|h| h.0 as isize)
}

/// Whether a press told as `from` only opens Project Night Sky's Start, never closing
/// it: Windows closes its own Start for it (`OPEN_ONLY`), or it's Win+S
/// (`SEARCH`), which opens it ready to search.
fn opens_only(from: usize) -> bool {
    from & (nightsky_win::alt_tab::OPEN_ONLY | nightsky_win::alt_tab::SEARCH) != 0
}

/// Whether a Win key alone at `time` is one not yet answered, noting it.
fn new_press(last: &mut Option<u32>, time: u32) -> bool {
    last.replace(time) != Some(time)
}

/// Explorer told of a press (`from` the shell) just after the hook told of
/// one: the same press, heard both ways (the hook's mask came too late for
/// Windows). Times are both on the tick clock.
fn shell_told_again(from: usize, last: Option<u32>, time: u32) -> bool {
    const SAME_PRESS_MS: u32 = 400;
    from & nightsky_win::shell_start::FROM_SHELL != 0 && last.is_some_and(|last| time.wrapping_sub(last) < SAME_PRESS_MS)
}

/// Lets whatever a run opens come to the front: Start has the keyboard now,
/// and a program started a moment later would otherwise only flash.
/// Ctrl+V into the window in front, once Start has gone from the front
/// and no key is held: within a second and a half, else nothing is sent.
/// True when it was sent.
fn paste_when_back() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let ours = std::process::id();
    let held = || [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN].iter().any(|k| {
        // SAFETY: a plain query.
        (unsafe { GetAsyncKeyState(i32::from(k.0)) } as u16 & 0x8000) != 0
    });
    let front_is_other = || {
        // SAFETY: plain queries of the window in front.
        unsafe {
            let w = GetForegroundWindow();
            let mut pid = 0u32;
            !w.is_invalid() && GetWindowThreadProcessId(w, Some(&mut pid)) != 0 && pid != ours
        }
    };
    let until = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < until {
        if front_is_other() && !held() {
            // A moment for the window to take its keyboard back.
            std::thread::sleep(Duration::from_millis(60));
            return front_is_other() && input::combo(&[VK_CONTROL.0, u16::from(b'V')]);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    false
}

pub(super) fn let_go() {
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    // SAFETY: a plain call; it only widens who may take the front.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_the_hook_and_explorer_both_tell_of_opens_start_once() {
        use nightsky_win::shell_start::FROM_SHELL;
        assert!(!shell_told_again(FROM_SHELL, None, 5000), "explorer alone");
        assert!(shell_told_again(FROM_SHELL, Some(5000), 5030), "the hook told it 30 ms before");
        assert!(!shell_told_again(FROM_SHELL, Some(5000), 5600), "a press of its own");
        assert!(!shell_told_again(0, Some(5000), 5030), "the hook's own presses go by their time");
    }

    #[test]
    fn a_win_press_both_hooks_tell_of_opens_start_once() {
        let mut last = None;
        assert!(new_press(&mut last, 5000), "the app's hook");
        assert!(!new_press(&mut last, 5000), "Night Sky Keys, the same press");
        assert!(new_press(&mut last, 5400), "the next press closes it");
        assert!(!new_press(&mut last, 5400));
    }

    #[test]
    fn win_s_and_a_press_that_found_windows_start_up_only_open() {
        use nightsky_win::alt_tab::{FROM_HELPER, OPEN_ONLY, SEARCH};
        assert!(!opens_only(0), "the Win key alone toggles");
        assert!(!opens_only(FROM_HELPER), "through Night Sky Keys too");
        assert!(opens_only(OPEN_ONLY));
        assert!(opens_only(SEARCH), "Win+S never closes it");
        assert!(opens_only(SEARCH | OPEN_ONLY | FROM_HELPER));
    }

    #[test]
    fn the_win_key_is_ours_only_with_its_switch_on_and_the_island_there() {
        let mut config = nightsky_engine::Config::defaults();
        assert!(win_key_on(&config), "on by default: the Win key opens Project Night Sky's Start");
        config.start.win_key = false;
        assert!(!win_key_on(&config), "switched off, it's Windows'");
        config.start.win_key = true;
        assert!(shell_on(&config), "in explorer too");
        config.start.in_explorer = false;
        assert!(win_key_on(&config) && !shell_on(&config), "nothing in explorer, and the key is still ours by the hook");
        config.start.in_explorer = true;
        config.island.enabled = false;
        assert!(!win_key_on(&config) && !shell_on(&config), "with the island off there is no Start to open");
    }

    #[test]
    fn win_n_is_taken_with_its_switch_on_and_a_dock_to_open_it() {
        use nightsky_win::shell_start::{WANT_NOTIFY, WANT_NUMBERS, WANT_SEARCH};
        let mut config = nightsky_engine::Config::defaults();
        config.island.dock = true;
        config.island.dock_keeps_taskbar = false;
        assert_eq!(shell_groups(&config), WANT_SEARCH | WANT_NUMBERS | WANT_NOTIFY);
        config.island.dock_keeps_taskbar = true;
        assert_eq!(shell_groups(&config), WANT_SEARCH | WANT_NOTIFY, "the clock's panel is the dock's, the taskbar kept or not");
        config.start.win_n = false;
        assert_eq!(shell_groups(&config), WANT_SEARCH, "switched off, it's Windows'");
        config.start.win_n = true;
        config.island.dock = false;
        assert_eq!(shell_groups(&config), WANT_SEARCH, "no dock, no clock to open");
    }

    #[test]
    fn win_a_is_taken_with_its_switch_on_a_dock_and_nightsky_running() {
        let mut config = nightsky_engine::Config::defaults();
        config.island.enabled = true;
        config.island.dock = true;
        assert!(quick_key_on(&config, false));
        assert!(!quick_key_on(&config, true), "paused, it's Windows'");
        config.start.win_a = false;
        assert!(!quick_key_on(&config, false), "switched off, it's Windows'");
        config.start.win_a = true;
        config.island.dock = false;
        assert!(!quick_key_on(&config, false), "no dock, no panel to open");
        config.island.dock = true;
        config.island.enabled = false;
        assert!(!quick_key_on(&config, false), "no island, no panel to open");
    }

    #[test]
    fn the_side_data_goes_on_open_then_on_change_at_most_once_a_second() {
        let mut feed = Feed::default();
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let a = crate::island::start_parts::sample_data();
        let mut b = a.clone();
        b.weather = Some("12° Fog".into());
        assert_eq!(feed.offer(a.clone(), at(0), true), Some(a.clone()), "opening sends it all");
        assert_eq!(feed.offer(a.clone(), at(1500), false), None, "nothing changed, nothing sent");
        assert_eq!(feed.offer(b.clone(), at(1600), false), Some(b.clone()), "a change goes");
        assert_eq!(feed.offer(a.clone(), at(2000), false), None, "but not twice within a second");
        assert_eq!(feed.offer(a.clone(), at(2600), false), Some(a.clone()), "it goes once the second is up");
        assert_eq!(feed.offer(a.clone(), at(2700), true), Some(a), "opening again sends it again");
    }

    #[test]
    fn events_say_when_they_are() {
        // 2026-11-30 12:00 UTC, an hour ahead of it.
        let noon = days(2026, 11, 30) * 86_400 + 12 * 3600;
        let hour = 3600;
        let when = |from_now: i64| event_time(noon + from_now, noon, hour);
        assert_eq!(when(-60), ("12:59".into(), "now".into()));
        assert_eq!(when(20 * 60), ("13:20".into(), "in 20 min".into()));
        assert_eq!(when(80 * 60), ("14:20".into(), "in 1 h 20 min".into()));
        assert_eq!(when(2 * hour), ("15:00".into(), "in 2 h".into()));
        assert_eq!(when(7 * hour), ("20:00".into(), "tonight".into()));
        assert_eq!(when(6 * hour + 60), ("19:01".into(), "tonight".into()));
        assert_eq!(when(21 * hour), ("10:00".into(), "tomorrow".into()));
        assert_eq!(when(50 * hour), ("15:00".into(), "later".into()));
        assert_eq!(days(1970, 1, 1), 0);
        assert_eq!(days(2000, 3, 1), 11_017);
    }

    #[test]
    fn the_sections_you_switch_off_are_hidden_and_the_web_line_names_its_engine() {
        let start = |toml: &str| nightsky_engine::Config::parse(toml).unwrap().start;
        assert!(hidden(&start("").sections).is_empty(), "every section shows by default");
        let off = start("[start.sections]\nnow_playing = false\nsystem = false\n");
        assert_eq!(hidden(&off.sections), [StartSection::Playing, StartSection::System]);
        let mut d = crate::island::start_parts::sample_data();
        d.hide(&hidden(&off.sections));
        assert!(d.playing.is_none() && d.power.is_none() && d.sound.is_none() && d.weather.is_some());
        assert_eq!(engine_name(nightsky_engine::WEB_ADDRESS), "bing.com");
        assert_eq!(engine_name("https://duckduckgo.com/?q=%s"), "duckduckgo.com");
        assert_eq!(engine_name("not an address"), "bing.com", "as web_search_url falls back to Bing");
        assert_eq!(start("").web_search_url("2+2").as_deref(), Some("https://www.bing.com/search?q=2%2B2"));
        assert_eq!(start("[start]\nweb_search = false\n").web_search_url("2+2"), None);
    }

    // With the dock off (the default), Start still has the system's data: the
    // reader runs while Start is open, a full read as it opens, and stops as it
    // closes; the dock's own reader is left to the dock.
    #[test]
    fn start_data_with_the_dock_off_has_power_network_and_notices() {
        assert_eq!(reader_for_start(false, true, false), Reader::Start, "the dock off: Start starts it");
        assert_eq!(reader_for_start(false, false, true), Reader::Stop, "and it stops as Start closes");
        assert_eq!(reader_for_start(true, true, true), Reader::Refresh, "the dock's: a full read on open");
        assert_eq!(reader_for_start(true, false, true), Reader::Leave, "the dock keeps its own");
        assert_eq!(reader_for_start(false, false, false), Reader::Leave);
        let status = nightsky_win::system::Status {
            network: Some(("Home 5G".into(), 70)),
            battery: Some((76, true)),
            battery_left: Some(65 * 60),
            notes: Some(vec![nightsky_win::system::Note { id: 1, app: "Mail".into(), app_id: String::new(), title: "Ana".into(), text: String::new(), ..Default::default() }]),
            paired: vec![nightsky_win::system::Paired { name: "Buds".into(), connected: true, ..Default::default() }],
            ..Default::default()
        };
        let mut d = StartData::default();
        put_system(&mut d, status);
        assert_eq!(d.power.as_ref().map(|p| (p.percent, p.charging, p.minutes)), Some((76, true, Some(65))));
        assert_eq!(d.network.as_ref().map(|n| (n.name.as_str(), n.bars)), Some(("Home 5G", 3)));
        assert_eq!(d.notices.iter().map(|n| (n.app.as_str(), n.text.as_str())).collect::<Vec<_>>(), [("Mail", "Ana")], "an empty text shows the title");
        assert_eq!(d.bluetooth.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["Buds"]);
    }

    // The outputs list round-trips: Windows' outputs come into the sides by
    // name with the one playing, and stepping through them from there comes
    // back round; the one before undoes the next.
    #[test]
    fn the_outputs_list_round_trips() {
        let out = |id: &str, name: &str, default: bool| nightsky_win::audio::Output { id: id.into(), name: name.into(), default, headphones: false, container: None };
        let outputs = [out("a", "Speakers", false), out("b", "Headphones", true), out("c", "Monitor", false)];
        let mut d = StartData::default();
        put_sound(&mut d, &outputs, 0.42, false);
        assert_eq!(d.outputs, ["Speakers", "Headphones", "Monitor"]);
        assert_eq!(d.sound.as_ref().map(|s| (s.output.as_str(), s.percent)), Some(("Headphones", 42)));
        // Round from the one playing, back to it.
        let mut at = d.outputs.iter().position(|o| *o == d.sound.as_ref().unwrap().output).unwrap();
        let start = at;
        let mut heard = Vec::new();
        for _ in 0..d.outputs.len() {
            let playing: Vec<bool> = (0..d.outputs.len()).map(|k| k == at).collect();
            at = output_step(&playing, true).unwrap();
            heard.push(d.outputs[at].as_str());
        }
        assert_eq!(heard, ["Monitor", "Speakers", "Headphones"]);
        assert_eq!(at, start);
        let playing: Vec<bool> = (0..3).map(|k| k == start).collect();
        let next = output_step(&playing, true).unwrap();
        assert_eq!(output_step(&(0..3).map(|k| k == next).collect::<Vec<_>>(), false), Some(start));
        // One output has nowhere to go.
        assert_eq!(output_step(&[true], true), None);
        assert_eq!(output_step(&[], false), None);
    }

    // A meeting due soon is a live activity as well as an event: the sides list
    // it once, as the event (with its Join), and what else runs stays.
    #[test]
    fn a_meeting_is_not_listed_twice() {
        let mut d = crate::island::start_parts::sample_data();
        let id = super::super::sources::meeting_id(1_764_513_000, "Stand-up");
        let meeting = crate::island::ActivityView { id: id.clone(), title: "Stand-up".into(), ..d.running[0].clone() };
        d.running.push(meeting);
        d.drop_listed(&[id]);
        assert_eq!(d.running.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["copy:sample"]);
    }

    #[test]
    fn a_desktop_is_found_by_its_name() {
        use nightsky_win::desktops::{Desktop, Desktops};
        let desk = |name: &str| Desktop { id: windows::core::GUID::zeroed(), name: name.into(), apps: Vec::new(), windows: 0 };
        let d = Desktops { list: vec![desk("Work"), desk(""), desk("Play time")], current: 0, full: true };
        assert_eq!(desktop_named(&d, "work"), Some(0));
        assert_eq!(desktop_named(&d, "desktop 2"), Some(1), "an unnamed one goes by its number");
        assert_eq!(desktop_named(&d, "play"), Some(2));
        assert_eq!(desktop_named(&d, "nope"), None);
        assert_eq!((bars(0), bars(1), bars(50), bars(100), bars(400)), (0, 1, 2, 4, 4));
    }
}
