//! Every widget keeps up with what it shows. The desk's own turns run here on
//! a made-up clock, with made-up music, weather and readings, and its windows
//! hidden. "Up to date" is what's in a widget's window, to the pixel: drawing
//! it again at the same moment must change nothing.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicU32;

use nightsky_widgets::kinds::{KINDS, PANEL, kind};
use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

use super::*;
use crate::desk::feed::{Meet, Playing, Sky};
use crate::desk::overlay::Input;
use crate::desk::pc::{Power, Told};
use crate::desk::sample;
use crate::desk::time::made_up;
use crate::lyrics::{self, Line, Lyrics};

/// What the made-up world says; each test has its own thread, and so its own.
#[derive(Default)]
struct World {
    feed: Feed,
    load: Vec<Told>,
    saver: bool,
    power: Option<Power>,
    levels: Arc<Mutex<[f32; BANDS]>>,
}

thread_local! {
    static WORLD: RefCell<World> = RefCell::default();
    static FORECASTS: Cell<u32> = const { Cell::new(0) };
}

fn world<R>(f: impl FnOnce(&mut World) -> R) -> R {
    WORLD.with(|w| f(&mut w.borrow_mut()))
}

fn feeds(f: impl FnOnce(&mut Feed)) {
    world(|w| {
        f(&mut w.feed);
        w.feed.generation += 1;
    });
}

fn ties() -> Ties {
    Ties {
        layer: |_, _| None,
        feed: || world(|w| w.feed.clone()),
        sky: |_| FORECASTS.set(FORECASTS.get() + 1),
        load: |_, told| {
            world(|w| w.load.push(told));
            pc::Watching::nothing()
        },
        saver: || world(|w| w.saver),
        power: || world(|w| w.power),
        sound: |_| (None, Spectrum::made_up(world(|w| w.levels.clone()))),
        cutout: || false,
    }
}

const MONITOR: isize = 77;
/// A little past the second, as a thread that was just woken is.
const PAST: Duration = Duration::from_millis(20);
const SECOND: Duration = Duration::from_secs(1);

type Looks = BTreeMap<u64, Vec<u8>>;

struct Stage {
    state: State,
    orders: Sender<Order>,
    inbox: Receiver<Order>,
    windows: Vec<HWND>,
    /// The windows asked for that were given, or lost.
    given: Vec<Wanted>,
    generation: u32,
    turns: u64,
    /// Kinds seen to change.
    lively: BTreeSet<&'static str>,
}

impl Stage {
    /// The desk at 21:41:00 on Thursday 24 December 2026, with these widgets.
    fn new(name: &str, kinds: &[(&str, Value)]) -> Self {
        begin();
        let dir = std::env::temp_dir().join(format!("nightsky-on-time-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: COM for composition on this test's thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let settings = Settings { was: Was::default(), calm: true, calendar_set: true, ..Settings::default() };
        let shared = Shared { thread: Arc::new(AtomicU32::new(0)), ..Shared::default() };
        let mut state = State::new(settings, dir, shared, channel(), reader::reader(|| ()), Offscreen::new(8, 8, 1.0).unwrap(), ties());
        let (w, h) = (1920, 1080);
        let per = nightsky_widgets::unit(w as f32, h as f32);
        let facts = state.known.facts([0.0; BANDS]);
        let measure = Sizes { g: state.ruler.gfx(), facts: &facts };
        let edit = Editing::new((w as f32 / per, h as f32 / per), Arc::new(Picture::flat([24.0, 22.0, 30.0])), Vec::new(), &Default::default(), &measure);
        // Its picture can't be read: it stands on a plain ground.
        state.screens.push(Screen { id: "made up".into(), monitor: MONITOR, rect: (0, 0, w, h), scale: 1.0, per, edit, reading: None, unread: Some("made up".into()), stock: Stock::default(), source: None, widgets: Vec::new(), sheet: None });
        let (orders, inbox) = channel();
        let mut s = Self { state, orders, inbox, windows: Vec::new(), given: Vec::new(), generation: 0, turns: 0, lively: BTreeSet::new() };
        for (k, own) in kinds {
            s.add(k, own);
        }
        s.run(PAST);
        s
    }

    fn add(&mut self, kind: &str, own: &Value) -> u64 {
        let id = self.does(Do::Add { kind: kind.into(), at: None }).choose.unwrap();
        for (key, value) in own.as_object().into_iter().flatten() {
            self.does(Do::Set { id: Some(id), key: key.clone(), value: value.clone(), hold: false });
        }
        id
    }

    fn does(&mut self, what: Do) -> Done {
        let said = format!("{what:?}");
        let done = self.state.act(0, what);
        assert_eq!(done.no, None, "{said}");
        done
    }

    fn send(&mut self, order: Order) {
        self.orders.send(order).unwrap();
    }

    /// One turn, and the windows it asked for, as the desktop layer gives them.
    fn turn(&mut self) -> Rest {
        self.turns += 1;
        let rest = self.state.turn(&self.inbox);
        if self.state.wanted == self.given {
            return rest;
        }
        self.given.clone_from(&self.state.wanted);
        let mut placed = Vec::new();
        for w in self.given.clone() {
            // The screen's window is made once; the pointer's aren't needed.
            if w.layer == Layer::Through && self.state.screens[0].sheet.is_none() {
                self.generation += 1;
                let hwnd = hidden_window();
                self.windows.push(hwnd);
                placed.push(Child { key: w.key, hwnd: hwnd.0 as isize, rect: w.rect, layer: w.layer, generation: self.generation });
            }
        }
        if placed.is_empty() {
            return rest;
        }
        self.state.note_tx.send(Note::Placed(placed)).unwrap();
        self.turn()
    }

    /// Time goes by as the thread lives it: it turns now, as something may
    /// have happened, and then only when it said it would.
    fn run(&mut self, by: Duration) {
        let end = time::instant() + by;
        loop {
            let rest = self.turn();
            let now = time::instant();
            let at = match rest {
                Rest::Frame => now + Duration::from_millis(16),
                Rest::Until(Some(at)) => at.max(now + Duration::from_millis(1)),
                Rest::Until(None) => end + SECOND,
            };
            made_up::pass(at.min(end) - now);
            if at > end {
                return;
            }
        }
    }

    /// Until just past the next whole second, or minute.
    fn run_to_next(&mut self, seconds: bool) {
        self.run(Duration::from_millis(time::local().ms_to_next(seconds).into()) + PAST);
    }

    fn name(&self, id: u64) -> &'static str {
        self.state.screens[0].edit.board.item(id).unwrap().kind.id
    }

    /// What's in each widget's window; while the editor is open, on its page.
    fn looks(&self) -> Looks {
        if let Some(o) = &self.state.editor {
            return o.pages.iter().enumerate().map(|(i, p)| (i as u64, p.shown())).collect();
        }
        self.state.screens[0].widgets.iter().filter(|w| w.fade.to > 0.0).filter_map(|w| Some((w.is.id, w.surface.as_ref().filter(|f| f.drawn)?.gfx.shown()))).collect()
    }

    /// Fails if a widget in sight shows anything but what it would show if it
    /// were drawn now.
    fn up_to_date(&mut self, when: &str) {
        let was = self.looks();
        if self.state.editor.is_none() {
            assert_eq!(was.len(), self.state.screens[0].widgets.iter().filter(|w| w.fade.to > 0.0).count(), "{when}: not all of them show");
        }
        let draws = self.draws();
        // Where a song is, is drawn a hundredth of it at a time.
        self.state.mark(|w| w.kind.id != "music/title");
        self.state.frame();
        self.state.shared.counts.draws.store(draws, Ordering::Relaxed);
        let now = self.looks();
        let page = self.state.editor.is_some();
        let late: Vec<String> = was.iter().filter(|(id, px)| now[*id] != **px).map(|(id, _)| if page { format!("page {id}") } else { self.name(*id).to_string() }).collect();
        assert!(late.is_empty(), "{when}: not up to date: {late:?}");
    }

    fn draws(&self) -> u64 {
        self.state.shared.counts.draws.load(Ordering::Relaxed)
    }

    /// Fails unless each of these kinds looks other than it did.
    fn changed(&mut self, was: &Looks, kinds: &[&'static str], when: &str) {
        let now = self.looks();
        for k in kinds {
            let of: Vec<u64> = self.state.screens[0].widgets.iter().filter(|w| w.is.kind.id == *k).map(|w| w.is.id).collect();
            assert!(!of.is_empty(), "no {k}");
            for id in of {
                assert!(was[&id] != now[&id], "{when}: {k} stood still");
            }
            self.lively.insert(k);
        }
    }

    /// Something happens: these change at once, and all is up to date.
    fn at_once(&mut self, when: &str, kinds: &[&'static str], happens: impl FnOnce(&mut Self)) {
        let was = self.looks();
        happens(self);
        self.run(Duration::from_millis(5));
        self.changed(&was, kinds, when);
        self.up_to_date(when);
    }

    /// For two seconds, all that shows seconds, plays or is measured
    /// changes within each.
    fn alive(&mut self, when: &str) {
        self.up_to_date(when);
        self.run_to_next(true);
        for n in 1..=2 {
            let was = self.looks();
            hears(n);
            measures(n);
            self.run(SECOND);
            let at = format!("{when}, {n} s on");
            if self.state.editor.is_some() {
                assert!(was != self.looks(), "{at}: the page stood still");
            } else {
                let moving: Vec<&'static str> = MOVING.iter().copied().filter(|k| self.state.screens[0].widgets.iter().any(|w| w.is.kind.id == *k)).collect();
                self.changed(&was, &moving, &at);
            }
        }
        self.up_to_date(&format!("{when}, a while on"));
    }

    /// Nothing is drawn, and hardly anything done, for widgets nobody sees.
    fn at_rest(&mut self, when: &str) {
        self.run(PAST);
        let (draws, turns) = (self.draws(), self.turns);
        self.run(Duration::from_secs(20));
        assert_eq!(self.draws(), draws, "{when}: drawn for nobody");
        assert!(self.turns - turns <= 3, "{when}: woke {} times in 20 s for nobody", self.turns - turns);
    }

    fn escape(&mut self) {
        heard(Heard::Editor(Input::Key { page: 0, vk: 0x1B, shift: false, ctrl: false }));
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.state.screens.clear();
        for w in &self.windows {
            // SAFETY: the test's own windows, on their own thread.
            let _ = unsafe { DestroyWindow(*w) };
        }
        let _ = std::fs::remove_dir_all(&self.state.dir);
    }
}

fn begin() {
    made_up::start(crate::desk::whole::tests::unix());
}

/// A window that is never shown.
fn hidden_window() -> HWND {
    use windows::Win32::UI::WindowsAndMessaging::WS_EX_NOREDIRECTIONBITMAP;
    // SAFETY: a plain window of one of Windows' own classes, on this thread.
    unsafe { CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, w!("Static"), w!(""), WS_POPUP, 0, 0, 1920, 1080, None, None, None, None) }.unwrap()
}

/// What changes each second while all goes on: with seconds on, a song
/// 100 s long whose words change each second, and a new reading each second.
const MOVING: &[&str] = &["clock/plain", "clock/date", "clock/outline", "clock/line", "music/title", "music/words", "sound/bars", "sound/line", "sound/mirror", "sound/dots", "sound/ring", "pc/rings", "pc/lines", "pc/network"];

fn hears(n: usize) {
    let levels = world(|w| w.levels.clone());
    *levels.lock().unwrap() = std::array::from_fn(|i| 0.2 + ((i + n) as f32 * 0.9).sin().abs() * 0.6);
}

/// A reading comes, to whoever asked for one last.
fn measures(n: usize) {
    world(|w| {
        if let Some(told) = w.load.last() {
            told(Some(Load { cpu: 10.0 + n as f32 * 7.0, memory: 30.0 + n as f32 * 5.0, down: n as f64 * 3e6, up: n as f64 * 1e6, ..Default::default() }));
        }
    });
}

fn plays(title: &str, playing: bool) {
    let track = Playing { title: title.into(), artist: "The Window Seats".into(), app: "Player".into(), app_id: "player".into(), playing, position: Some(10.0), duration: Some(100.0), read: time::instant(), art: None };
    let lines = (0..100).map(|i| Line { at: f64::from(i), text: format!("line {i} of {title}") }).collect();
    let words = Lyrics { artist: track.artist.clone(), title: title.into(), found: lyrics::Found::Synced, lines };
    feeds(|f| (f.playing, f.lyrics) = (Some(track), Some(Arc::new(words))));
}

fn weather(temp: i32) {
    let Sky::Got { mut forecast, .. } = sample::feed(&Feed::default(), time::unix()).sky else { unreachable!() };
    forecast.temp_c = temp;
    forecast.hours.iter_mut().for_each(|h| h.temp_c += temp);
    forecast.days.iter_mut().for_each(|d| d.high += temp);
    (forecast.icon, forecast.sunset) = ("rain", Some(1000 + temp as u16));
    feeds(|f| f.sky = Sky::Got { forecast, at: time::instant() });
}

fn meeting(title: &str, minutes: i64) {
    let start = time::unix() + minutes * 60;
    feeds(|f| f.meetings = vec![Meet { title: title.into(), start, end: start + 1800, link: None }]);
}

/// Every kind there is, those that can with seconds.
fn everything() -> Vec<(&'static str, Value)> {
    KINDS
        .iter()
        .filter(|k| k.id != PANEL)
        .map(|k| {
            let mut own = json!({});
            if k.has.contains(&"seconds") {
                own["seconds"] = json!(true);
            }
            if k.id == "day/todo" {
                own["list"] = json!([["Water the plants", false]]);
            }
            (k.id, own)
        })
        .collect()
}

fn all_of_it(name: &str) -> Stage {
    begin();
    world(|w| w.power = Some(Power { percent: 82, charging: false, on_charger: false, left: Some(19_200) }));
    plays("Late train home", true);
    weather(4);
    meeting("Design review", 12);
    hears(0);
    let mut s = Stage::new(name, &everything());
    // The first reading, and a device that says how charged it is.
    measures(0);
    s.send(Order::Device { name: "Mouse".into(), connected: true, battery: Some(41) });
    s.run(PAST);
    s
}

#[test]
fn every_kind_changes_when_what_it_shows_does() {
    let mut s = all_of_it("kinds");
    s.alive("from the start");

    let next_minute = ["clock/plain", "clock/date", "clock/stacked", "clock/day", "clock/words", "clock/hands", "clock/outline", "clock/line", "more/clocks", "day/next"];
    let was = s.looks();
    s.run_to_next(false);
    s.changed(&was, &next_minute, "the next minute");
    s.up_to_date("the next minute");

    s.at_once("paused", &["music/buttons"], |_| plays("Late train home", false));
    s.at_once("another track", &["music/title", "music/cover", "music/buttons", "music/words"], |_| plays("Night bus", true));
    s.alive("another track");
    s.at_once("the weather", &["weather/now", "weather/hours", "weather/days", "weather/sun", "weather/sentence"], |_| weather(9));
    s.at_once("a meeting", &["day/next", "day/today"], |_| meeting("Call home", 25));
    s.at_once("a meeting another day", &["day/next", "day/today", "date/month"], |_| meeting("Dentist", 2 * 24 * 60));
    s.at_once("the charger", &["pc/battery"], |s| {
        world(|w| w.power = Some(Power { percent: 83, charging: true, on_charger: true, left: Some(3600) }));
        s.send(Order::Power);
    });
    s.at_once("a device", &["pc/devices"], |s| s.send(Order::Device { name: "Headphones".into(), connected: true, battery: Some(76) }));
    // A battery that only runs down says nothing: it's looked at each minute.
    let was = s.looks();
    world(|w| w.power = Some(Power { percent: 51, charging: false, on_charger: false, left: None }));
    s.run_to_next(false);
    s.changed(&was, &["pc/battery"], "the battery ran down");
    let id = |s: &Stage, k: &str| s.state.screens[0].widgets.iter().find(|w| w.is.kind.id == k).unwrap().is.id;
    for (k, key, value) in [("day/note", "note", json!("Ring the garage")), ("day/todo", "list", json!([["Water the plants", true]])), ("more/words", "words", json!("Slow is smooth"))] {
        let id = id(&s, k);
        s.at_once(key, &[kind(k).unwrap().id], |s| _ = s.does(Do::Set { id: Some(id), key: key.into(), value, hold: false }));
    }

    // Over midnight, to the second.
    let days = ["date/today", "date/week", "date/month", "date/year", "day/countdown", "clock/date", "clock/day"];
    let t = time::local();
    made_up::pass(Duration::from_secs(((23 - u64::from(t.hour)) * 60 + 59 - u64::from(t.minute)) * 60 + 57 - u64::from(t.second)));
    s.run_to_next(true);
    s.run(SECOND);
    assert_eq!((time::local().day, time::local().hour, time::local().second), (24, 23, 59));
    let was = s.looks();
    s.run(SECOND);
    assert_eq!((time::local().day, time::local().hour, time::local().second), (25, 0, 0));
    s.changed(&was, &days, "midnight");
    s.up_to_date("midnight");

    // The moon in two days' time, six hours at a time.
    let was = s.looks();
    for _ in 0..8 {
        made_up::pass(Duration::from_secs(6 * 3600 - 60));
        s.run_to_next(false);
    }
    s.changed(&was, &["more/moon"], "two days on");
    s.up_to_date("two days on");

    let still: Vec<&str> = KINDS.iter().map(|k| k.id).filter(|k| *k != PANEL && !s.lively.contains(k)).collect();
    assert!(still.is_empty(), "nothing was seen to change {still:?}");
}

#[test]
fn all_goes_on_after_the_editor_and_a_change_of_wallpaper() {
    let mut s = all_of_it("editor");
    for by_panel in [false, true] {
        let how = if by_panel { "closed from the side panel" } else { "closed with Esc" };
        s.send(Order::Edit);
        s.run(PAST);
        assert!(s.state.editor.is_some(), "the editor opens");
        s.alive("in the editor");
        if by_panel {
            s.send(Order::Ask(Ask::Close, Box::new(|_| ())));
        } else {
            s.escape();
        }
        s.run(PAST);
        assert!(s.state.editor.is_none(), "the editor closes");
        s.alive(how);
    }
    // Opened over a covered screen, whose clocks stood still.
    s.send(Order::Covered(vec![MONITOR]));
    s.run(PAST);
    s.send(Order::Edit);
    s.run(PAST);
    s.alive("in the editor over a window");
    s.escape();
    s.at_rest("covered again");
    s.send(Order::Covered(Vec::new()));
    s.run(PAST);
    s.alive("uncovered after the editor");

    let picture = |light: u8| {
        let (w, h) = (192u32, 108u32);
        let pixels = Arc::new([light, light / 2, 90, 255].repeat((w * h) as usize));
        vec![crate::wall::Shown { screen: "made up".into(), rect: (0, 0, 1920, 1080), pixels, width: w, height: h, place: fit::Place { dst: fit::Rect::new(0.0, 0.0, 1920.0, 1080.0), tile: false } }]
    };
    s.send(Order::Started { seconds: 1.2, path: "made up 1".into(), shown: picture(200) });
    s.alive("while the wallpaper changes");
    s.send(Order::Landed);
    s.run(PAST);
    let since = Instant::now();
    while s.state.screens[0].reading.is_none() {
        assert!(since.elapsed() < Duration::from_secs(20), "the picture is read");
        std::thread::sleep(Duration::from_millis(5));
        s.turn();
    }
    s.run(SECOND);
    s.alive("on another wallpaper");
    s.send(Order::Started { seconds: 0.5, path: "made up 2".into(), shown: picture(60) });
    s.run(Duration::from_secs(5));
    s.alive("after a change that never landed");
}

/// All goes on after `way` took everything out of sight, for a while, for a
/// moment, and under a window.
fn back_in_sight(name: &str, way: fn(&mut Stage, bool)) {
    let mut s = all_of_it(&name.replace(' ', "-"));
    way(&mut s, true);
    s.at_rest(name);
    way(&mut s, false);
    s.run(PAST);
    s.alive(&format!("after {name}"));
    way(&mut s, true);
    s.run(Duration::from_millis(300));
    way(&mut s, false);
    s.run(PAST);
    s.alive(&format!("after {name} for a moment"));
    s.send(Order::Covered(vec![MONITOR]));
    way(&mut s, true);
    s.run(PAST);
    way(&mut s, false);
    if name != "covered" {
        s.at_rest("still covered");
    }
    s.send(Order::Covered(Vec::new()));
    s.run(PAST);
    s.alive("uncovered last");
}

#[test]
fn all_goes_on_after_a_window_covered_it() {
    back_in_sight("covered", |s, on| s.send(Order::Covered(if on { vec![MONITOR] } else { Vec::new() })));
}

#[test]
fn all_goes_on_after_a_lock() {
    back_in_sight("locked", |_, on| heard(Heard::Locked(on)));
}

#[test]
fn all_goes_on_after_the_display_was_off() {
    back_in_sight("dark", |_, on| heard(Heard::Display(!on)));
}

#[test]
fn all_goes_on_after_the_idle_screen() {
    back_in_sight("idle", |s, on| s.send(Order::Aside(Aside::Idle, on)));
}

#[test]
fn all_goes_on_after_the_lock_screen_stood_before_it() {
    back_in_sight("lock screen", |s, on| s.send(Order::Aside(Aside::Lock, on)));
}

/// Its own rule hides a widget, and shows it again.
#[test]
fn seconds_go_on_when_a_hidden_clock_comes_back() {
    begin();
    plays("Late train home", true);
    let mut s = Stage::new("hidden", &[]);
    let id = s.add("clock/plain", &json!({ "seconds": true, "when": "music" }));
    s.run(PAST);
    s.alive("music plays");
    plays("Late train home", false);
    s.at_rest("no music, so no clock");
    plays("Late train home", true);
    s.run(PAST);
    s.alive("music plays again");
    // Under the pointer only.
    s.does(Do::Set { id: Some(id), key: "when".into(), value: json!("always"), hold: false });
    s.does(Do::Set { id: Some(id), key: "hover".into(), value: json!("only"), hold: false });
    s.at_rest("the pointer is elsewhere");
    s.state.screens[0].widgets[0].over = true;
    s.run(PAST);
    s.alive("under the pointer");
}

#[test]
fn all_goes_on_after_a_sleep_a_change_of_clock_and_a_new_desktop() {
    let mut s = all_of_it("sleep");
    let hour = Duration::from_secs(3600);
    // Whole hours and days end at the same minute they began.
    for (name, slept) in [("a nap", Duration::from_secs(1000)), ("eight hours", hour * 8), ("two days", hour * 48)] {
        s.run(PAST);
        made_up::pass(slept);
        plays("Late train home", true);
        heard(Heard::Woke);
        s.run(PAST);
        s.alive(name);
    }
    for (name, by) in [("another zone", 5 * 3600), ("an hour back", -3600), ("a day back", -86_400), ("half a minute", 30), ("two years", 2 * 365 * 86_400)] {
        made_up::set_wall(time::unix() + by);
        heard(Heard::TimeChanged);
        s.run(PAST);
        s.alive(name);
    }
    // Explorer starts again: the window goes, and another comes.
    for _ in 0..2 {
        let sheet = |s: &Stage| s.state.screens[0].sheet.as_ref().map(|h| h.hwnd);
        let was = sheet(&s);
        s.state.note_tx.send(Note::Lost).unwrap();
        s.given.clear();
        s.run(PAST);
        assert!(sheet(&s).is_some() && sheet(&s) != was, "another window");
        let made = s.state.screens[0].sheet.as_ref().unwrap().made.as_ref().expect("something to show in it");
        assert_eq!(made.order.len(), s.state.screens[0].widgets.len(), "every widget is in the new window");
        s.alive("a new desktop");
    }
    s.state.renderer_lost();
    s.run(SECOND);
    s.alive("another renderer");
    s.send(Order::Curtain(Some(true)));
    s.run(SECOND);
    s.up_to_date("behind the curtain");
    s.send(Order::Curtain(Some(false)));
    s.run(SECOND);
    s.alive("the curtain open again");
    s.send(Order::Settings(Box::new(Settings { calendar_set: true, calm: true, ..Settings::default() })));
    s.run(PAST);
    s.alive("other settings");
}

/// Battery saver takes seconds away at once and gives them back, also where
/// the clock's own tick sees it before Windows says so.
#[test]
fn no_seconds_are_left_standing_in_battery_saver() {
    let mut s = Stage::new("saver", &[("clock/plain", json!({ "seconds": true }))]);
    s.alive("no saver");
    for told in [true, false] {
        for on in [true, false] {
            world(|w| w.saver = on);
            if told {
                s.send(Order::Power);
                s.run(PAST);
            } else {
                // A battery saver that ends is seen at the next minute.
                s.run_to_next(on);
            }
            if on {
                s.up_to_date("battery saver");
                s.at_rest("battery saver");
            } else {
                s.alive("after battery saver");
            }
        }
    }
}

/// Where nothing showed seconds, the thread slept until the next minute.
#[test]
fn seconds_go_as_soon_as_they_are_asked_for() {
    let mut s = Stage::new("asked", &[("clock/date", json!({}))]);
    s.run_to_next(false);
    s.run(Duration::from_secs(5));
    s.add("clock/outline", &json!({ "seconds": true }));
    s.run(PAST);
    s.run_to_next(true);
    for _ in 0..3 {
        let was = s.looks();
        s.run(SECOND);
        s.changed(&was, &["clock/outline"], "a clock was added");
    }
    let mut s = Stage::new("switched", &[("clock/date", json!({}))]);
    s.run_to_next(false);
    s.run(Duration::from_secs(5));
    s.does(Do::Set { id: None, key: "seconds".into(), value: json!(true), hold: false });
    s.run(PAST);
    s.alive("seconds switched on");
}

/// What it costs: how often the thread turns in ten minutes.
#[test]
fn the_thread_rests_unless_something_moves() {
    let rests = |name: &str, kinds: &[(&str, Value)], editing: bool, turns: std::ops::RangeInclusive<u64>| {
        world(|w| *w = World::default());
        weather(4);
        let mut s = Stage::new(name, kinds);
        if editing {
            s.send(Order::Edit);
        }
        s.run(SECOND);
        s.run_to_next(false);
        let was = s.turns;
        s.run(Duration::from_secs(600));
        let n = s.turns - was;
        assert!(turns.contains(&n), "{name}: {n} turns in ten minutes");
    };
    let six = ["clock/date", "date/month", "weather/now", "day/todo", "more/moon", "more/words"].map(|k| (k, json!({})));
    // One to begin with, and one a minute.
    rests("six", &six, false, 10..=12);
    rests("six-edited", &six, true, 10..=12);
    rests("seconds", &[("clock/plain", json!({ "seconds": true }))], false, 600..=602);
}
