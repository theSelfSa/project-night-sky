//! What has to be looked for: videos popped out of a browser, File Explorer's
//! copies, Steam's downloads, games being played, and who's on the microphone.
//! Windows says nothing of these to the app's window, so a thread of their own
//! looks once windows open or come to the front, every couple of seconds while
//! one of them is going on, and now and then otherwise. The app's thread only
//! hears of what changed.

use std::cell::Cell;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nightsky_win::pop_out::PopOut;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, OBJID_WINDOW, PM_NOREMOVE, PM_REMOVE, PeekMessageW, PostMessageW, PostThreadMessageW, QS_ALLINPUT,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_USER,
};

/// Between looks while something's going on, and just after windows stirred.
const LOOK: Duration = Duration::from_secs(2);
/// Between looks otherwise, in case something was never heard.
const REST: Duration = Duration::from_secs(10);
/// How long a window gets to settle once it's shown.
const SETTLE: Duration = Duration::from_millis(300);
/// Looks at the quicker pace after windows stirred: a window can go on top, or
/// fill the screen, well after it shows.
const AFTER_STIR: u32 = 3;
/// What's going on is said again this often though nothing changed, well
/// inside the time its activities last without word.
const AGAIN: Duration = Duration::from_secs(6);
/// Steam's files are read this often, and the microphone's users while no one
/// is on it (Windows says when that changes: this is only in case).
const STEAM: Duration = Duration::from_secs(10);
const CALLS: Duration = Duration::from_secs(30);

/// What's wanted, from the settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Wants {
    /// The browsers whose pop-outs are looked for, by file name.
    pub browsers: Vec<String>,
    pub calls: bool,
    pub copies: bool,
    pub steam: bool,
    pub games: bool,
    /// Your Games, by path.
    pub yours: Vec<String>,
}

/// A game being played: its process, by the id Steam gives it until that's found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Game {
    pub id: String,
    pub name: String,
    /// Its program's file.
    pub path: Option<String>,
    /// When its program started, in seconds since 1970.
    pub started: Option<i64>,
    pub window: Option<isize>,
    pub steam: bool,
}

/// What a look found.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Found {
    pub pop_outs: Vec<PopOut>,
    /// Who's using the microphone, and the camera.
    pub mics: Vec<String>,
    pub cameras: Vec<String>,
    /// File Explorer's copy windows and what they say.
    pub copies: Vec<(isize, String)>,
    /// Steam's downloads: (app id, name, bytes done, bytes in all, paused).
    pub steam: Vec<(String, String, u64, u64, bool)>,
    pub games: Vec<Game>,
}

impl Found {
    /// Something here moves on, or ends, with nothing to say so.
    fn live(&self) -> bool {
        !self.pop_outs.is_empty() || self.kept_fresh()
    }

    /// Something here is an activity that goes if it's not heard of again.
    fn kept_fresh(&self) -> bool {
        !(self.mics.is_empty() && self.copies.is_empty() && self.steam.is_empty() && self.games.is_empty())
    }
}

/// When to look next.
#[derive(Debug)]
struct Pace {
    next: Instant,
    last: Option<Instant>,
    /// Looks left at the quicker pace.
    quick: u32,
}

impl Pace {
    fn new(now: Instant) -> Self {
        Self { next: now, last: None, quick: 0 }
    }

    /// Windows stirred: a look once they've settled, though never more often
    /// than while something's going on. One due sooner stays, so a burst
    /// can't put it off.
    fn stirred(&mut self, now: Instant) {
        self.quick = AFTER_STIR;
        let soon = self.last.map_or(now + SETTLE, |l| (l + LOOK).max(now + SETTLE));
        self.next = self.next.min(soon);
    }

    /// A look at once.
    fn hurry(&mut self, now: Instant) {
        self.next = now;
    }

    fn due(&self, now: Instant) -> bool {
        now >= self.next
    }

    fn wait(&self, now: Instant) -> Duration {
        self.next.saturating_duration_since(now)
    }

    /// Looked, with something going on or not.
    fn looked(&mut self, now: Instant, live: bool) {
        self.last = Some(now);
        self.next = now + if live || self.quick > 0 { LOOK } else { REST };
        self.quick = self.quick.saturating_sub(1);
    }
}

/// Something read less often than the looks go.
#[derive(Default)]
pub(super) struct Every(Option<Instant>);

impl Every {
    /// Whether `each` has gone by since it was last read; if so, it's read now.
    pub(super) fn due(&mut self, now: Instant, each: Duration) -> bool {
        // Looks a moment early still count.
        let due = self.0.is_none_or(|at| now.duration_since(at) + SETTLE >= each);
        if due {
            self.0 = Some(now);
        }
        due
    }
}

/// What the thread keeps between looks.
#[derive(Default)]
struct Looker {
    steam: Every,
    calls: Every,
    seek: Every,
    found: Found,
    /// Games seen in front: (process, name, window), kept while the process
    /// runs, so one put behind other windows still counts.
    games: Vec<(u32, String, isize)>,
    /// The game Steam says is running: (app id, name, its process once found).
    steam_game: Option<(String, String, Option<u32>)>,
}

impl Looker {
    fn look(&mut self, wants: &Wants, now: Instant) {
        let f = &mut self.found;
        f.pop_outs = nightsky_win::pop_out::all(&wants.browsers);
        f.copies = if wants.copies { nightsky_win::window::copy_windows() } else { Vec::new() };
        if !wants.steam {
            f.steam.clear();
        } else if self.steam.due(now, STEAM) {
            f.steam = nightsky_win::steam::downloading();
        }
        if !wants.calls {
            (f.mics, f.cameras) = Default::default();
        } else if self.calls.due(now, if f.mics.is_empty() { CALLS } else { STEAM }) {
            (f.mics, f.cameras) = (nightsky_win::privacy::users("microphone"), nightsky_win::privacy::users("webcam"));
        }
        self.look_at_games(wants, now);
    }

    /// Games being played: the one Steam says is running, and a game in front
    /// of you (full screen from a games folder, or one of your Games).
    fn look_at_games(&mut self, wants: &Wants, now: Instant) {
        use nightsky_win::{focus, process, steam};
        if !wants.games {
            self.games.clear();
            self.steam_game = None;
            self.found.games.clear();
            return;
        }
        self.games.retain(|(pid, ..)| process::alive(*pid));
        // Steam's: its process is looked for once, then now and then until found.
        match (steam::running_game(), &mut self.steam_game) {
            (None, was) => *was = None,
            (Some(id), Some((was, _, pid))) if *was == id => {
                if pid.is_none_or(|p| !process::alive(p)) && self.seek.due(now, CALLS) {
                    *pid = steam::game(&id).and_then(|(_, dir)| process::started_in(&dir));
                }
            }
            (Some(id), was) => {
                self.seek = Every(Some(now));
                let (name, pid) = match steam::game(&id) {
                    Some((name, dir)) => (name, process::started_in(&dir)),
                    None => ("a Steam game".into(), None),
                };
                *was = Some((id, name, pid));
            }
        }
        // The one in front.
        if let Some((hwnd, exe, title)) = focus::foreground() {
            let pid = focus::foreground_pid();
            if pid != 0 && !self.games.iter().any(|(p, ..)| *p == pid) {
                let path = focus::path_of_window(hwnd).unwrap_or_default();
                let yours = !path.is_empty() && wants.yours.iter().any(|g| g.eq_ignore_ascii_case(&path));
                if yours || focus::looks_like_game(hwnd) {
                    let name = if title.trim().is_empty() { exe.trim_end_matches(".exe").to_string() } else { title.trim().chars().take(40).collect() };
                    self.games.push((pid, name, hwnd));
                }
            }
        }
        self.found.games = together(&self.games, self.steam_game.as_ref(), |pid| (focus::path_of(pid), process::started_unix(pid)));
    }
}

/// The games seen in front and the one Steam says is running, each once:
/// Steam's name wins for its own process.
fn together(seen: &[(u32, String, isize)], steam: Option<&(String, String, Option<u32>)>, of: impl Fn(u32) -> (Option<String>, Option<i64>)) -> Vec<Game> {
    let game = |id: String, name: &str, pid: Option<u32>, window: Option<isize>, steam: bool| {
        let (path, started) = pid.map_or((None, None), &of);
        Game { id, name: name.to_string(), path, started, window, steam }
    };
    let mut all: Vec<Game> = seen.iter().map(|(pid, name, window)| game(game_id(Some(*pid), None), name, Some(*pid), Some(*window), false)).collect();
    if let Some((id, name, pid)) = steam {
        let key = game_id(*pid, Some(id));
        match all.iter_mut().find(|g| g.id == key) {
            Some(g) => (g.name, g.steam) = (name.clone(), true),
            None => all.push(game(key, name, *pid, None, true)),
        }
    }
    all
}

/// A game's live activity: by its process, or by its Steam id until that's found.
fn game_id(pid: Option<u32>, steam: Option<&str>) -> String {
    match (pid, steam) {
        (Some(pid), _) => format!("game:{pid}"),
        (None, Some(id)) => format!("game:steam:{id}"),
        (None, None) => "game:".into(),
    }
}

/// Whether the app hears of a look: something changed, it asked, or what's
/// going on is due to be said again.
fn worth_saying(now: &Found, said: Option<&Found>, asked: bool, since: Duration) -> bool {
    asked || said != Some(now) || (now.kept_fresh() && since >= AGAIN)
}

/// Posted to the thread: windows stirred; look at once; look at once, who's on
/// the microphone too.
const STIR: u32 = WM_USER + 1;
const HURRY: u32 = WM_USER + 2;
const CALLS_CHANGED: u32 = WM_USER + 3;

thread_local! {
    /// A window opened or came to the front since the last time round.
    static STIRRED: Cell<bool> = const { Cell::new(false) };
}

/// A window shown, or come to the front.
unsafe extern "system" fn on_event(_hook: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, _child: i32, _thread: u32, _time: u32) {
    if object != OBJID_WINDOW.0 {
        return;
    }
    if event == EVENT_SYSTEM_FOREGROUND || (event == EVENT_OBJECT_SHOW && could_matter(&nightsky_win::focus::class(hwnd.0 as isize))) {
        STIRRED.set(true);
    }
}

/// Windows that could be a pop-out or a copy, by their class.
fn could_matter(class: &str) -> bool {
    matches!(class, "MozillaDialogClass" | "Chrome_WidgetWin_1" | "OperationStatusWindow")
}

/// The thread that looks.
pub(super) struct Looks {
    thread: u32,
    wants: Arc<Mutex<Wants>>,
    found: Arc<Mutex<Found>>,
}

impl Looks {
    /// Starts looking; `message` is posted to `hwnd` when there's something to hear.
    pub(super) fn start(wants: Wants, hwnd: isize, message: u32) -> Option<Self> {
        let (wants, found) = (Arc::new(Mutex::new(wants)), Arc::new(Mutex::new(Found::default())));
        let (tx, rx) = std::sync::mpsc::channel();
        let (w, f) = (wants.clone(), found.clone());
        std::thread::Builder::new().name("nightsky-looks".into()).spawn(move || {
            let mut msg = MSG::default();
            // SAFETY: a first peek makes this thread's message queue, so that
            // what's posted from now on is kept.
            let id = unsafe {
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                GetCurrentThreadId()
            };
            let _ = tx.send(id);
            run(&w, &f, hwnd, message);
        })
        .ok()?;
        rx.recv().ok().map(|thread| Self { thread, wants, found })
    }

    fn post(&self, message: u32) {
        // SAFETY: wakes our own thread's message loop.
        let _ = unsafe { PostThreadMessageW(self.thread, message, WPARAM(0), LPARAM(0)) };
    }

    /// The settings may have changed: with others, a look at once.
    pub(super) fn want(&self, wants: Wants) {
        let mut now = self.wants.lock().unwrap_or_else(|p| p.into_inner());
        if *now != wants {
            *now = wants;
            drop(now);
            self.hurry();
        }
    }

    /// Windows changed in a way the thread doesn't hear (one fills the screen).
    pub(super) fn stirred(&self) {
        self.post(STIR);
    }

    /// Looks now, and says what it finds.
    pub(super) fn hurry(&self) {
        self.post(HURRY);
    }

    /// Someone began or stopped using the microphone or camera.
    pub(super) fn calls_changed(&self) {
        self.post(CALLS_CHANGED);
    }

    /// What was found last.
    pub(super) fn found(&self) -> Found {
        self.found.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

fn run(wants: &Mutex<Wants>, found: &Mutex<Found>, hwnd: isize, message: u32) {
    let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
    // SAFETY: hooks of this thread, which pumps messages below for as long as
    // the process lives.
    unsafe {
        for event in [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_SHOW] {
            if SetWinEventHook(event, event, None, Some(on_event), 0, 0, flags).is_invalid() {
                crate::log::warn("activities: windows opening aren't heard; looking now and then");
            }
        }
    }
    let (mut looker, mut pace) = (Looker::default(), Pace::new(Instant::now()));
    let (mut said, mut said_at, mut asked) = (None, Instant::now(), true);
    loop {
        let wait = pace.wait(Instant::now());
        if !wait.is_zero() {
            // SAFETY: waits for this thread's messages, or the time.
            // Rounded up, so it doesn't wake just before the time.
            unsafe { MsgWaitForMultipleObjectsEx(None, wait.as_millis() as u32 + 1, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        }
        let mut msg = MSG::default();
        // SAFETY: this thread's own messages; the hooks are called from here.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            match msg.message {
                STIR if msg.hwnd.is_invalid() => STIRRED.set(true),
                HURRY | CALLS_CHANGED if msg.hwnd.is_invalid() => {
                    asked |= msg.message == HURRY;
                    looker.calls = Every::default();
                    pace.hurry(Instant::now());
                }
                // SAFETY: standard dispatch.
                _ => unsafe {
                    DispatchMessageW(&msg);
                },
            }
        }
        let now = Instant::now();
        if STIRRED.take() {
            pace.stirred(now);
        }
        if !pace.due(now) {
            continue;
        }
        let wanted = wants.lock().unwrap_or_else(|p| p.into_inner()).clone();
        looker.look(&wanted, now);
        pace.looked(now, looker.found.live());
        if worth_saying(&looker.found, said.as_ref(), asked, said_at.elapsed()) {
            *found.lock().unwrap_or_else(|p| p.into_inner()) = looker.found.clone();
            (said, said_at, asked) = (Some(looker.found.clone()), now, false);
            // SAFETY: posts to the app's window.
            let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), message, WPARAM(0), LPARAM(0)) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_looks_soon_after_windows_stir_every_two_seconds_while_something_goes_on_and_seldom_at_rest() {
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let mut p = Pace::new(t);
        assert!(p.due(t), "at once, first");
        p.looked(t, false);
        assert_eq!(p.wait(t), REST);
        // Windows stir long after the last look: once they've settled, and a
        // burst doesn't put it off.
        p.stirred(at(5000));
        p.stirred(at(5200));
        assert!(!p.due(at(5299)) && p.due(at(5300)));
        // Then a few more looks, and rest again.
        let waits: Vec<Duration> = (0..5)
            .map(|_| {
                let now = p.next;
                p.looked(now, false);
                p.wait(now)
            })
            .collect();
        assert_eq!(waits, [LOOK, LOOK, LOOK, REST, REST]);
        // Stirring all the time (a tooltip here, a menu there): never more
        // often than while something's going on.
        let now = p.next;
        p.looked(now, false);
        p.stirred(now + Duration::from_millis(10));
        assert_eq!(p.wait(now), LOOK);
        // Something going on.
        let now = p.next;
        p.quick = 0;
        p.looked(now, true);
        assert_eq!(p.wait(now), LOOK);
        p.hurry(now);
        assert!(p.due(now));
    }

    #[test]
    fn what_is_read_less_often_waits_its_turn() {
        let t = Instant::now();
        let mut e = Every::default();
        assert!(e.due(t, STEAM));
        assert!(!e.due(t + LOOK, STEAM) && !e.due(t + LOOK * 4, STEAM));
        assert!(e.due(t + LOOK * 5, STEAM));
        assert!(!e.due(t + LOOK * 6, STEAM), "from when it was last read");
    }

    #[test]
    fn the_app_hears_of_changes_and_of_what_goes_on_now_and_then() {
        let copying = |title: &str| Found { copies: vec![(1, title.into())], ..Default::default() };
        let (none, some) = (Found::default(), copying("45% complete"));
        let soon = Duration::from_secs(2);
        assert!(worth_saying(&none, None, false, soon), "the first look");
        assert!(!worth_saying(&none, Some(&none), false, AGAIN * 100), "nothing, still");
        assert!(worth_saying(&none, Some(&none), true, soon), "asked");
        assert!(worth_saying(&some, Some(&none), false, soon) && worth_saying(&none, Some(&some), false, soon));
        assert!(worth_saying(&copying("46% complete"), Some(&some), false, soon));
        assert!(!worth_saying(&some, Some(&some), false, soon) && worth_saying(&some, Some(&some), false, AGAIN));
        // A pop-out stays until it's gone, but it closes with nothing said.
        let video = PopOut { hwnd: 1, exe: "zen.exe".into(), title: String::new(), kind: nightsky_win::pop_out::Kind::Video, family: nightsky_win::pop_out::Family::Firefox };
        let floating = Found { pop_outs: vec![video], ..Default::default() };
        assert!(floating.live() && !worth_saying(&floating, Some(&floating), false, AGAIN * 100));
        assert!(some.live() && !none.live());
    }

    #[test]
    fn a_game_is_known_by_its_process_with_steams_name_for_its_own() {
        assert_eq!(game_id(Some(4242), Some("291550")), "game:4242", "its process, once found, is what it is");
        assert_eq!(game_id(None, Some("291550")), "game:steam:291550");
        let of = |pid: u32| (Some(format!("C:\\{pid}.exe")), Some(i64::from(pid)));
        let seen = [(7, "Window title".to_string(), 70), (9, "Another".to_string(), 90)];
        let one = together(&seen, Some(&("291550".into(), "Brawlhalla".into(), Some(7))), of);
        assert_eq!(one.len(), 2, "one game, not two");
        assert_eq!((one[0].name.as_str(), one[0].steam, one[0].window, one[0].started), ("Brawlhalla", true, Some(70), Some(7)));
        assert!(!one[1].steam);
        // Its process not found yet.
        let two = together(&[], Some(&("291550".into(), "Brawlhalla".into(), None)), of);
        assert_eq!((two[0].id.as_str(), &two[0].path, two[0].started), ("game:steam:291550", &None, None));
    }

    /// The thread itself: it says what it finds at once, when it's asked, and
    /// not again while nothing changes.
    #[test]
    fn the_thread_says_what_it_finds_when_asked() {
        let mut msg = MSG::default();
        // SAFETY: a message-only use of this test thread's own queue: a post
        // to no window goes to the posting thread, so a real one is made.
        let hwnd = unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE};
            CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("Static"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)
        }
        .unwrap();
        const HEARD: u32 = WM_USER + 60;
        // Nothing wanted but pop-outs of a browser that isn't.
        let looks = Looks::start(Wants { browsers: vec!["no-such-browser.exe".into()], ..Default::default() }, hwnd.0 as isize, HEARD).unwrap();
        let mut heard = |within: Duration| {
            let until = Instant::now() + within;
            while Instant::now() < until {
                // SAFETY: this window's own messages.
                if unsafe { PeekMessageW(&mut msg, Some(hwnd), HEARD, HEARD, PM_REMOVE) }.as_bool() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            false
        };
        assert!(heard(Duration::from_secs(5)), "its first look");
        assert_eq!(looks.found(), Found::default());
        looks.stirred();
        assert!(!heard(Duration::from_millis(600)), "nothing new to say");
        looks.hurry();
        assert!(heard(Duration::from_secs(5)), "asked");
        looks.want(Wants { browsers: Vec::new(), ..Default::default() });
        assert!(heard(Duration::from_secs(5)), "other settings");
        looks.want(Wants { browsers: Vec::new(), ..Default::default() });
        assert!(!heard(Duration::from_millis(300)), "the same settings");
    }

    /// What a look costs here, and how often windows are heard for a minute:
    /// `cargo test -p nightsky-daemon -- --ignored --nocapture what_the_looks_cost`.
    /// Counts and times only.
    #[test]
    #[ignore = "timings, for a person to read"]
    fn what_the_looks_cost() {
        let wants = Wants { browsers: vec!["chrome.exe".into(), "zen.exe".into(), "msedge.exe".into(), "firefox.exe".into()], calls: true, copies: true, steam: true, games: true, yours: Vec::new() };
        let time = |what: &str, f: &mut dyn FnMut()| {
            let t = Instant::now();
            (0..20).for_each(|_| f());
            println!("{what:<28} {:.3} ms", t.elapsed().as_secs_f64() * 50.0);
        };
        let mut looker = Looker::default();
        time("all of it", &mut || {
            (looker.steam, looker.calls) = Default::default();
            looker.look(&wants, Instant::now());
        });
        time("a look between", &mut || looker.look(&wants, Instant::now()));
        time("pop-outs", &mut || drop(nightsky_win::pop_out::all(&wants.browsers)));
        time("copies", &mut || drop(nightsky_win::window::copy_windows()));
        time("steam's downloads", &mut || drop(nightsky_win::steam::downloading()));
        time("microphone and camera", &mut || drop((nightsky_win::privacy::users("microphone"), nightsky_win::privacy::users("webcam"))));
        time("games", &mut || looker.look_at_games(&wants, Instant::now()));
    }
}
