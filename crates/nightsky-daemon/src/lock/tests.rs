use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nightsky_engine::lock_config::LockDesigns;

use super::*;

#[derive(Default)]
struct Fake {
    installed: Cell<bool>,
    mark: RefCell<String>,
    cutout: Cell<bool>,
    unix: Cell<u64>,
    day: RefCell<String>,
    broken: Cell<bool>,
    set: RefCell<Vec<Option<String>>>,
    title: RefCell<String>,
    moves: Cell<bool>,
    up: Cell<bool>,
    dark: Cell<bool>,
    private: Cell<bool>,
    /// What it did for the live wallpaper, in order.
    did: RefCell<Vec<&'static str>>,
}

impl World for Rc<Fake> {
    fn installed(&self) -> bool {
        self.installed.get()
    }
    fn screen(&self) -> Option<(u32, u32)> {
        Some((4, 2))
    }
    fn wallpaper(&self) -> Option<Wallpaper> {
        Some(Wallpaper { file: "w.jpg".into(), mark: self.mark.borrow().clone(), cutout: self.cutout.get().then(|| "c.png".into()), moves: self.moves.get() })
    }
    fn layers(&self, from: &Wallpaper, px: (u32, u32)) -> Result<Layers, String> {
        if self.broken.get() {
            return Err("broken".into());
        }
        let p = Pixels { w: px.0, h: px.1, bgra: vec![7; (px.0 * px.1 * 4) as usize] };
        Ok(Layers { front: from.cutout.as_ref().map(|_| p.clone()), back: Some(p), ..Default::default() })
    }
    fn still(&self, _: Design, _: (u32, u32), _: &Layers, to: &Path) -> Result<(), String> {
        std::fs::write(to, b"picture").map_err(|e| e.to_string())
    }
    fn set_picture(&self, file: Option<PathBuf>) {
        self.set.borrow_mut().push(file.map(|f| f.file_name().unwrap().to_string_lossy().into_owned()));
    }
    fn told(&self, s: &Settings) -> pack::Told {
        let song = nightsky_lockart::Song { title: self.title.borrow().clone(), artist: String::new() };
        pack::Told { hour24: s.hour24, song: Some(pack::Until { what: song, until: u64::MAX }), ..Default::default() }
    }
    fn weather(&self, _: &str) {}
    fn window_up(&self) -> bool {
        self.up.get()
    }
    fn lit(&self) -> bool {
        !self.dark.get()
    }
    fn play(&self, on: bool) {
        self.did.borrow_mut().push(if on { "play" } else { "stop" });
    }
    fn widgets_aside(&self, on: bool) {
        self.did.borrow_mut().push(if on { "widgets go" } else { "widgets come" });
    }
    fn moving(&self) -> Result<(), String> {
        if self.private.get() { Err("something is there".into()) } else { Ok(()) }
    }
    fn unix(&self) -> u64 {
        self.unix.get()
    }
    fn day(&self) -> String {
        self.day.borrow().clone()
    }
}

struct Case {
    world: Rc<Fake>,
    keeper: Keeper<Rc<Fake>>,
    folder: PathBuf,
    now: Instant,
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn over_wallpaper(name: &str) -> Case {
    let mut c = case(name, LockDesigns::Theme);
    c.keeper.settings.lock.behind = LockBehind::Wallpaper;
    c.keeper.settings.theme = "washi".into();
    c.world.moves.set(true);
    c.wait(1);
    c.windows_took_it();
    c
}

fn settings(on: bool, designs: LockDesigns) -> Settings {
    Settings { lock: LockSettings { on, designs, ..Default::default() }, theme: "mine".into(), hour24: true, ..Default::default() }
}

fn case(name: &str, designs: LockDesigns) -> Case {
    let folder = std::env::temp_dir().join(format!("nightsky-lock-keeper-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let world = Rc::new(Fake::default());
    world.installed.set(true);
    world.unix.set(10_000);
    let now = Instant::now();
    Case { keeper: Keeper::new(world.clone(), folder.clone(), settings(true, designs), false, now), world, folder, now }
}

impl Case {
    /// Time goes on, on both clocks, with a look every second.
    fn wait(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.now += Duration::from_secs(1);
            self.world.unix.set(self.world.unix.get() + 1);
            self.keeper.step(self.now);
        }
    }
    fn tell(&mut self, t: Tell) {
        self.keeper.on(t, self.now);
    }
    fn windows_took_it(&mut self) {
        self.tell(Tell::PictureSet(Ok(())));
    }
    fn sets(&self) -> usize {
        self.world.set.borrow().len()
    }
    fn prepared(&self) -> Option<Design> {
        pack::read_scene(&self.folder).ok().map(|p| p.design)
    }
}

#[test]
fn the_design_and_windows_picture_come_once_and_not_again_for_nothing() {
    let mut c = case("once", LockDesigns::Theme);
    c.wait(1);
    assert_eq!((c.sets(), c.prepared()), (1, Some(Design::Quiet)));
    assert!(!c.folder.join(STATE).exists(), "ended here, the next run makes both again");
    c.windows_took_it();
    assert_eq!(pack::read_facts(&c.folder).map(|t| t.hour24), Ok(true));
    c.wait(2000);
    assert_eq!(c.sets(), 1, "nothing changed");
    // Project Night Sky starts again: what's there is right.
    c.keeper = Keeper::new(c.world.clone(), c.folder.clone(), settings(true, LockDesigns::Theme), false, c.now);
    c.wait(20);
    assert_eq!(c.sets(), 1);
}

/// As Project Night Sky starts there's enough to do: what's ready from the last run does
/// for a minute, unless the user asks for something else or unlocks the PC.
#[test]
fn a_start_makes_the_next_picture_later_and_a_choice_at_once() {
    let mut c = case("start", LockDesigns::Theme);
    c.wait(1);
    c.windows_took_it();
    let again = |c: &mut Case, mark: &str, s: Settings| {
        *c.world.mark.borrow_mut() = mark.into();
        c.keeper = Keeper::new(c.world.clone(), c.folder.clone(), s, false, c.now);
    };
    let theme = || settings(true, LockDesigns::Theme);
    // Another wallpaper since the last run.
    again(&mut c, "since", theme());
    c.wait(STARTING.as_secs() - 1);
    assert_eq!((c.sets(), c.prepared()), (1, Some(Design::Quiet)), "the last run's does meanwhile");
    let status = c.keeper.status();
    assert_eq!((status["waiting"].as_bool(), status["design"].as_str()), (Some(false), Some(Design::Quiet.id())), "and is said to be the next");
    c.wait(2);
    assert_eq!(c.sets(), 2, "then it's made");
    c.windows_took_it();
    // A choice in Settings, a moment after a start.
    again(&mut c, "again", theme());
    c.wait(3);
    c.tell(picks(&["dive"]));
    c.keeper.step(c.now);
    assert_eq!((c.sets(), c.prepared()), (3, Some(Design::Dive)));
    c.windows_took_it();
    // A choice while it's locked waits, and says so.
    c.tell(Tell::Locked(true));
    c.tell(picks(&["hatch"]));
    c.keeper.step(c.now);
    assert_eq!(c.keeper.status()["waiting"], true);
    c.tell(picks(&["dive"]));
    c.tell(Tell::Locked(false));
    c.keeper.step(c.now);
    assert_eq!((c.sets(), &c.keeper.status()["waiting"]), (3, &json!(false)));
    // Unlocked, as after a sign-in.
    again(&mut c, "unlocked", theme());
    c.tell(Tell::Locked(false));
    c.wait(5);
    assert_eq!(c.sets(), 4);
    c.windows_took_it();
    // Chosen while Project Night Sky wasn't running: what's there isn't one of them.
    let Tell::Settings(s) = picks(&["neon"]) else { unreachable!() };
    again(&mut c, "unlocked", *s);
    c.wait(1);
    assert_eq!((c.sets(), c.prepared()), (5, Some(Design::Neon)));
    c.windows_took_it();
    // Another version made what's there.
    c.keeper.state.made = "0.1.0 neon".into();
    c.keeper.keep();
    let Tell::Settings(s) = picks(&["neon"]) else { unreachable!() };
    again(&mut c, "unlocked", *s);
    c.wait(1);
    assert_eq!(c.sets(), 6);
}

fn picks(p: &[&str]) -> Tell {
    let mut s = settings(true, LockDesigns::Picks);
    s.lock.picks = p.iter().map(|d| d.to_string()).collect();
    Tell::Settings(Box::new(s))
}

/// 2026-12-23: a choice was kept waiting for five minutes after the last one,
/// and turning it off and on for it left nothing to show at all.
#[test]
fn a_choice_is_there_at_once_however_often_it_is_made() {
    let mut c = case("choice", LockDesigns::Theme);
    c.keeper.step(c.now);
    for (n, d) in [Design::Hatch, Design::Dive, Design::Neon, Design::Dial, Design::Hatch, Design::Flip].into_iter().enumerate() {
        c.tell(picks(&[d.id()]));
        // No time goes by.
        c.keeper.step(c.now);
        assert_eq!(c.prepared(), Some(d));
        c.windows_took_it();
        c.windows_took_it();
        assert_eq!(c.sets(), n + 2);
        assert_eq!(State::read(&serde_json::from_slice(&std::fs::read(c.folder.join(STATE)).unwrap()).unwrap()).design, Some(d));
    }
    // Off, on, and locked straight after.
    c.tell(Tell::Settings(Box::new(settings(false, LockDesigns::Theme))));
    c.keeper.step(c.now);
    assert_eq!(c.prepared(), None);
    c.tell(picks(&["dive"]));
    c.keeper.step(c.now);
    c.tell(Tell::Locked(true));
    assert_eq!(c.prepared(), Some(Design::Dive));
}

#[test]
fn windows_is_given_one_picture_at_a_time_and_the_last_one_wins() {
    let mut c = case("queue", LockDesigns::Theme);
    c.keeper.step(c.now);
    for d in ["hatch", "dive", "neon"] {
        c.tell(picks(&[d]));
        c.keeper.step(c.now);
    }
    assert_eq!((c.sets(), c.prepared()), (1, Some(Design::Neon)), "Windows is still at the first");
    c.windows_took_it();
    assert_eq!(c.sets(), 2, "the last, and none of those between");
    assert!(!c.folder.join(STATE).exists());
    c.windows_took_it();
    c.wait(1000);
    assert_eq!(c.sets(), 2);
    assert_eq!(c.keeper.state.design, Some(Design::Neon));
    assert!(c.folder.join(STATE).exists());
}

#[test]
fn one_added_to_the_picks_is_the_next_to_be_seen() {
    let mut c = case("added", LockDesigns::Theme);
    c.tell(picks(&["launch"]));
    c.keeper.step(c.now);
    c.windows_took_it();
    c.tell(picks(&["launch", "dial"]));
    c.keeper.step(c.now);
    c.windows_took_it();
    assert_eq!(c.prepared(), Some(Design::Dial));
    c.tell(Tell::Locked(true));
    c.tell(Tell::Locked(false));
    c.wait(3);
    assert_eq!(c.prepared(), Some(Design::Launch), "then the one whose turn it was");
    // All of them: none was picked, so the one that's there stays.
    c.windows_took_it();
    c.tell(Tell::Settings(Box::new(settings(true, LockDesigns::All))));
    c.wait(5);
    assert_eq!(c.prepared(), Some(Design::Launch));
}

#[test]
fn nothing_there_is_put_right_even_while_locked() {
    let mut c = case("missing", LockDesigns::Theme);
    c.tell(Tell::Locked(true));
    c.wait(1);
    assert_eq!(c.prepared(), Some(Design::Quiet));
    c.windows_took_it();
    *c.world.mark.borrow_mut() = "another".into();
    c.tell(Tell::Look);
    c.wait(1000);
    assert_eq!(c.sets(), 1, "but what's there stays while it's locked");
}

#[test]
fn a_wallpaper_is_followed_at_once_and_one_that_never_rests_now_and_then() {
    let mut c = case("follow", LockDesigns::Theme);
    c.wait(1);
    c.windows_took_it();
    let another = |c: &mut Case, n: u64, wait: u64| {
        *c.world.mark.borrow_mut() = format!("wallpaper {n}");
        c.tell(Tell::Look);
        c.wait(wait);
        c.windows_took_it();
        c.sets()
    };
    for n in 1..=QUICK {
        assert_eq!(another(&mut c, n, 3), n as usize + 1, "one the user sets is there in a moment");
    }
    let had = c.sets();
    // Every half minute, for an hour.
    let after = (0..120).map(|n| another(&mut c, 100 + n, 30)).last().unwrap() - had;
    assert!((11..=13).contains(&after), "{after} in an hour");
    // A choice doesn't wait for it.
    c.tell(picks(&["dive"]));
    c.keeper.step(c.now);
    assert_eq!(c.prepared(), Some(Design::Dive));
}

#[test]
fn every_unlock_brings_the_next_design() {
    let mut c = case("turns", LockDesigns::All);
    c.wait(1);
    c.windows_took_it();
    let mut last = c.prepared();
    for n in 2..8 {
        c.tell(Tell::Locked(true));
        c.wait(5);
        assert_eq!(c.prepared(), last, "never while it's locked");
        c.tell(Tell::Locked(false));
        c.wait(3);
        assert_eq!(c.sets(), n, "and right after, however soon it was locked again");
        c.windows_took_it();
        assert_ne!(c.prepared(), last);
        last = c.prepared();
    }
}

#[test]
fn turned_off_or_taken_off_leaves_nothing() {
    for taken_off in [false, true] {
        let mut c = case(if taken_off { "taken" } else { "off" }, LockDesigns::Theme);
        c.wait(1);
        c.windows_took_it();
        if taken_off {
            c.world.installed.set(false);
            c.tell(Tell::Look);
        } else {
            c.tell(Tell::Settings(Box::new(settings(false, LockDesigns::Theme))));
        }
        c.wait(10);
        assert_eq!(c.world.set.borrow().last(), Some(&None), "Windows' own picture goes back");
        assert_eq!(std::fs::read_dir(&c.folder).unwrap().count(), 0);
        c.wait(2000);
        assert_eq!(c.sets(), 2, "once");
    }
}

#[test]
fn off_from_the_start_it_touches_nothing() {
    let mut c = case("never", LockDesigns::Theme);
    c.keeper.settings = settings(false, LockDesigns::Theme);
    c.wait(2000);
    assert_eq!(c.sets(), 0);
    assert!(!c.folder.exists());
}

#[test]
fn a_picture_windows_refuses_does_not_keep_the_design_away() {
    let mut c = case("refused", LockDesigns::Theme);
    c.wait(1);
    c.tell(Tell::PictureSet(Err("the lock screen isn't in Picture mode".into())));
    assert_eq!(c.prepared(), Some(Design::Quiet));
    assert!(c.keeper.trouble.is_some());
}

#[test]
fn a_wallpaper_that_cannot_be_read_is_tried_again_and_the_last_one_stays() {
    let mut c = case("broken", LockDesigns::Theme);
    c.world.broken.set(true);
    c.wait(100);
    assert_eq!((c.sets(), c.prepared()), (0, None));
    c.world.broken.set(false);
    c.wait(300);
    assert_eq!(c.sets(), 1);
}

#[test]
fn what_it_says_changes_while_locked() {
    let mut c = case("says", LockDesigns::Theme);
    c.wait(1);
    c.windows_took_it();
    c.tell(Tell::Locked(true));
    *c.world.title.borrow_mut() = "Next".into();
    c.tell(Tell::Facts);
    c.wait(1);
    assert_eq!(pack::read_facts(&c.folder).unwrap().song.unwrap().what.title, "Next");
    assert!(std::fs::read_to_string(c.folder.join(place::SEEN)).unwrap().contains("Windows said it locked"));
}

#[test]
fn a_design_can_be_tried_without_being_set_up() {
    let c = case("try", LockDesigns::Theme);
    c.world.installed.set(false);
    assert_eq!(c.keeper.prepare_try(Some("quiet")), Ok((Design::Quiet, false)));
    assert_eq!(pack::read_scene(&c.folder.join(place::TRY)).unwrap().design, Design::Quiet);
    assert_eq!(c.keeper.prepare_try(None), Ok((Design::Quiet, false)));
    assert!(c.keeper.prepare_try(Some("..")).is_err());
    assert_eq!(c.sets(), 0);
}

#[test]
fn a_design_stands_on_what_it_was_told_to() {
    let mut c = case("grounds", LockDesigns::Theme);
    let ground = |c: &Case| pack::read_scene(&c.folder).map(|p| (p.design, p.layers.ground, p.layers.back.is_some())).unwrap();
    c.keeper.settings.theme = "washi".into();
    c.world.cutout.set(true);
    c.wait(1);
    c.windows_took_it();
    assert_eq!(ground(&c), (Design::Paper, Ground::Own, false));
    for (moves, want) in [(false, Ground::Wallpaper), (true, Ground::Clear)] {
        c.world.moves.set(moves);
        let mut s = c.keeper.settings.clone();
        s.lock.behind = LockBehind::Wallpaper;
        c.tell(Tell::Settings(Box::new(s)));
        c.tell(Tell::Look);
        c.wait(400);
        c.windows_took_it();
        assert_eq!(ground(&c), (Design::Paper, want, true));
        assert_eq!(c.keeper.state.moves, moves);
    }
}

#[test]
fn a_live_wallpaper_plays_only_while_the_lock_screen_shows_it() {
    let mut c = over_wallpaper("live");
    let moves = |c: &Case| pack::read_facts(&c.folder).unwrap().moves.is_some();
    c.wait(5);
    assert!(c.world.did.borrow().is_empty(), "nothing while unlocked");
    c.tell(Tell::Locked(true));
    c.wait(2);
    assert_eq!(c.world.did.borrow()[..], ["widgets go"], "not before the window is there");
    c.world.up.set(true);
    c.wait(2);
    assert!(moves(&c));
    // The PIN page, back, and the display off.
    c.world.up.set(false);
    c.wait(2);
    assert!(!moves(&c));
    c.world.up.set(true);
    c.wait(300);
    assert!(moves(&c), "said again before it runs out");
    c.world.dark.set(true);
    c.wait(2);
    assert!(!moves(&c));
    c.tell(Tell::Locked(false));
    assert_eq!(c.world.did.borrow()[..], ["widgets go", "play", "stop", "play", "stop", "widgets come"]);
    assert!(c.keeper.stage.is_none());
}

#[test]
fn with_anything_else_on_the_desktop_the_still_stays() {
    let mut c = over_wallpaper("private");
    c.world.private.set(true);
    c.world.up.set(true);
    c.tell(Tell::Locked(true));
    c.wait(100);
    assert!(pack::read_facts(&c.folder).unwrap().moves.is_none());
    assert_eq!(c.world.did.borrow()[..], ["widgets go", "play", "stop"], "it isn't played for nothing");
    c.tell(Tell::Locked(false));
    assert_eq!(c.world.did.borrow().last(), Some(&"widgets come"));
}

#[test]
fn a_picture_that_stays_moves_nothing() {
    let mut c = over_wallpaper("stays");
    c.world.moves.set(false);
    c.tell(Tell::Look);
    c.wait(400);
    c.windows_took_it();
    c.world.up.set(true);
    c.tell(Tell::Locked(true));
    c.wait(10);
    assert!(c.world.did.borrow().is_empty());
}

#[test]
fn trying_a_design_over_a_live_wallpaper_gives_the_desktop_back() {
    let mut c = over_wallpaper("trying");
    for came in [true, false] {
        c.world.did.borrow_mut().clear();
        c.tell(Tell::Try(None, Box::new(|_| {})));
        if came {
            c.world.up.set(true);
            c.wait(2);
            assert!(pack::read_facts(&c.folder.join(place::TRY)).unwrap().moves.is_some());
            assert!(pack::read_facts(&c.folder).unwrap().moves.is_none(), "only the one being tried");
            c.world.up.set(false);
        }
        c.wait(30);
        assert_eq!(c.world.did.borrow().first(), Some(&"widgets go"));
        assert_eq!(c.world.did.borrow().last(), Some(&"widgets come"));
        assert!(c.keeper.stage.is_none());
    }
}

/// What the picture for the PIN page leaves behind: the graphics card's
/// memory and the driver's threads, for a person to read. `cargo test -p
/// nightsky-daemon -- --ignored --nocapture what_a_lock_picture_leaves`.
#[test]
#[ignore = "makes graphics devices; prints what's left"]
fn what_a_lock_picture_leaves() {
    use crate::vram;
    // As in Project Night Sky: window motion's device and the wallpaper's are there first.
    println!("at first: {} threads", vram::threads());
    let motion = crate::wall::gpu::Gpu::new().unwrap();
    println!("one device: {} threads", vram::threads());
    let paper = crate::wall::gpu::Gpu::new().unwrap();
    let card = vram::card(&motion.device);
    println!("before: {} threads, {:.0} MB", vram::threads(), vram::used(&card));
    for i in 1..=3 {
        std::thread::spawn(|| drop(nightsky_lockart::still(Design::ALL[0], (2560, 1600), &Layers::default()).unwrap())).join().unwrap();
        let now = vram::threads();
        std::thread::sleep(Duration::from_secs(2));
        println!("{i} made and let go: {now} threads, {} two seconds later, {:.0} MB", vram::threads(), vram::used(&card));
    }
    drop((motion, paper));
}
