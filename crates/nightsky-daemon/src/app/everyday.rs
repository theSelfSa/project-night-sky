//! The app's side of everyday wallpapers: starting the thread, carrying the
//! actions to it, making the changes it decides on (each kind its own way),
//! and telling it, and you, what landed.

use std::collections::HashMap;

use super::App;
use super::actions::Ran;
use crate::everyday::history::Shown;
use crate::everyday::library::{Entry, Kind};
use crate::everyday::{Ask, Change, Do, Op, Picked, Service, Settings, chip};
use crate::island::{Show, Tone, WallShow};
use crate::wall::machine::Taker;
use crate::wallpaper::live::Tell;

/// Everyday use on the app.
#[derive(Default)]
pub(super) struct Everyday {
    pub service: Option<Service>,
    /// Changes given to the wall thread, by its id: what each one is.
    pub pending: HashMap<u64, Change>,
    pub picker_open: bool,
    /// The switcher held on Win+W, by its number, and whether Win was let go.
    pub hold: Option<(u32, bool)>,
    pub holds: u32,
    /// The last keys the hooks told, newest first.
    win_w: Vec<(usize, u32)>,
    /// The picker's style last time, so a random one isn't it again.
    pub style: Option<nightsky_theme::WallPicker>,
    /// When the last wallpaper action was asked for: its change is timed from there.
    pub pressed: Option<std::time::Instant>,
    /// The theme's light or dark, as last told.
    pub dark: Option<bool>,
    /// The wallpaper as the dock shows it.
    pub menu: crate::island::WallMenu,
    /// Where on the screen the next change was asked from (the dock), and when.
    pub from: Option<((f32, f32), std::time::Instant)>,
    /// Wallpaper Engine's `config.json` is watched, for changes made in it.
    pub engine_watched: bool,
}

impl App {
    fn everyday_settings(&self) -> Settings {
        let c = self.engine.config();
        let folders = crate::launch::every_wallpaper_folder(&c.launch, &c.wallpaper_sources);
        Settings { chosen: crate::launch::wallpapers_chosen(&c.launch, &c.wallpaper_sources), sets: c.wallpaper_sets.clone(), legacy_seconds: c.launch.wallpaper_every_s(), folders, engine: c.wallpaper_engine.show }
    }

    pub(super) fn everyday_start(&mut self) {
        if self.everyday.service.is_none() {
            let sources = self.wall_sources.service.as_ref().map(crate::wallpaper::Service::asker);
            self.everyday.service = Service::start(self.everyday_settings(), sources, Box::new(super::channel::enqueue_everyday));
        }
        if !self.everyday.engine_watched {
            self.everyday.engine_watched = watch_engine_config();
        }
        self.everyday_reloaded();
    }

    /// The settings or the theme changed.
    pub(super) fn everyday_reloaded(&mut self) {
        let settings = self.everyday_settings();
        let dark = crate::paths::mode_for_pictures(self.engine.config()) == nightsky_theme::Mode::Dark;
        if let Some(s) = &self.everyday.service {
            s.ask(Ask::Settings(Box::new(settings)));
            if self.everyday.dark != Some(dark) {
                s.ask(Ask::Dark(dark));
            }
        }
        self.everyday.dark = Some(dark);
        self.live_video_settings();
        self.everyday_menu();
    }

    /// Takes Win+W and Win+Shift+W from Windows' Widgets, or gives them back.
    pub(super) fn sync_wall_key(&self) {
        nightsky_win::alt_tab::set_wall(wall_key_on(self.engine.config(), self.paused()), self.hwnd.0 as isize);
    }

    /// Win+W, held as Alt+Tab is, as told by the hooks at the key's `time`:
    /// the switcher comes up on the next wallpaper (back: the one before)
    /// and moves on with each press; Win let go chooses, Esc leaves all as
    /// it was. Both hooks may tell one key: the second, with the same time,
    /// is dropped.
    pub(super) fn on_win_w(&mut self, what: usize, time: u32) {
        use nightsky_win::shell_start::{WALL_CANCEL, WALL_LET_GO, WALL_NEXT, WALL_PREVIOUS};
        if time != 0 {
            let told = (what, time);
            if self.everyday.win_w.contains(&told) {
                return;
            }
            self.everyday.win_w.truncate(7);
            self.everyday.win_w.insert(0, told);
        }
        let show = |w| Show::WallPick(w);
        match what {
            WALL_NEXT | WALL_PREVIOUS => {
                if !wall_key_on(self.engine.config(), self.paused()) {
                    return;
                }
                let by = if what == WALL_NEXT { 1 } else { -1 };
                match self.everyday.hold {
                    Some((_, false)) => self.island.show(show(WallShow::Step(by))),
                    // The picker's open for choosing: the key moves in it.
                    None if self.everyday.picker_open => self.island.show(show(WallShow::Step(by))),
                    _ => {
                        self.everyday.holds = self.everyday.holds.wrapping_add(1);
                        self.everyday.hold = Some((self.everyday.holds, false));
                        self.wall_pick_held(Some((self.everyday.holds, by)));
                    }
                }
            }
            WALL_LET_GO => {
                if let Some((_, gone @ false)) = self.everyday.hold.as_mut() {
                    *gone = true;
                    self.everyday.pressed = Some(std::time::Instant::now());
                    self.island.show(show(WallShow::LetGo));
                }
            }
            WALL_CANCEL => {
                if let Some((_, gone @ false)) = self.everyday.hold.as_mut() {
                    *gone = true;
                    self.island.show(show(WallShow::Close));
                }
            }
            _ => {}
        }
    }

    /// The switcher held on Win, opened as `id`, is over; a newer one may
    /// be up already.
    pub(super) fn wall_hold_over(&mut self, id: u32) {
        if self.everyday.hold.is_some_and(|h| h.0 == id) {
            self.wall_picker_over();
        }
    }

    pub(super) fn wall_picker_over(&mut self) {
        self.everyday.hold = None;
        self.wall.preview_end();
        self.everyday_picker(false);
    }

    /// Windows' dialog for a folder of wallpapers, on a thread of its own:
    /// the folder is kept in the settings and one of its wallpapers comes.
    pub(super) fn wallpaper_folder(&mut self, owner: Option<isize>) -> Ran {
        let Some(tx) = self.everyday.service.as_ref().map(Service::asker) else { return Ran::Failed("wallpapers aren't running".into()) };
        let island = self.island.clone();
        let _ = std::thread::Builder::new().name("nightsky-wall-folder".into()).spawn(move || {
            // SAFETY: COM for Windows' dialog on this thread.
            let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
            // Cancelled: nothing changes.
            let Some(dir) = nightsky_win::apps::pick(true, owner).map(std::path::PathBuf::from) else { return };
            let failed = |reason: String| super::work::report(Some(super::work::Done::Failed { label: "Wallpaper".into(), reason }));
            if crate::everyday::library::files_in(std::slice::from_ref(&dir), true).is_empty() {
                return failed("No pictures or videos in that folder".into());
            }
            if let Err(why) = crate::everyday::folder::keep(&dir) {
                return failed(why);
            }
            island.show(Show::WallPick(WallShow::Close));
            let _ = tx.send(Ask::Op(Op::Folder(dir)));
        });
        Ran::Shown
    }

    pub(super) fn everyday_op(&mut self, op: Op) -> Ran {
        self.everyday.pressed = Some(std::time::Instant::now());
        match &self.everyday.service {
            Some(s) => {
                s.ask(Ask::Op(op));
                Ran::Shown
            }
            None => Ran::Failed("wallpapers aren't running".into()),
        }
    }

    pub(super) fn everyday_ask(&self, a: Ask) {
        if let Some(s) = &self.everyday.service {
            s.ask(a);
        }
    }

    pub(super) fn everyday_picker(&mut self, open: bool) {
        if self.everyday.picker_open != open {
            self.everyday.picker_open = open;
            self.wall.picker(open);
            if open {
                // The folders as they are now: one may have come or gone.
                self.everyday_ask(Ask::Settings(Box::new(self.everyday_settings())));
            }
            self.everyday_ask(Ask::Picker(open));
        }
    }

    /// What the thread decided.
    pub(super) fn on_everyday(&mut self, d: Do) {
        match d {
            Do::Change(c) => self.everyday_apply(c),
            // What Next and Previous would show is made ready.
            Do::Ahead(paths) => self.wall.prepare(paths),
            Do::Said { icon, label } => {
                self.island.show(Show::Did { icon: icon.into(), label });
                // Kept, or another set: the dock's menu says so.
                self.everyday_menu();
            }
            Do::Failed(reason) => self.island.show(Show::Failed { label: "Wallpaper".into(), reason }),
        }
    }

    /// Makes a change the way its kind is made.
    fn everyday_apply(&mut self, c: Change) {
        // A video on those screens stops first: the change starts from the
        // still under it.
        self.video_stop(c.screens.as_deref());
        match c.kind {
            Kind::Lively if !crate::wallpaper::lively::running() => {
                self.island.show(Show::Failed { label: c.name.clone(), reason: "Lively isn't running".into() });
            }
            Kind::Lively => {
                self.wall_pick_live_from_everyday(&c.key, c.screens.clone());
                // Lively never says it landed: as asked is as shown.
                self.everyday_shown(&c);
            }
            _ => {
                // A Wallpaper Engine item goes to the wall by its key: the
                // wall plays the change into its still and holds until it draws.
                let Some(file) = (if c.kind == Kind::Engine { Some(c.key.clone()) } else { c.file.clone() }) else { return };
                let (taker, effect, here) = match &c.picked {
                    Some(Picked { effect, here }) => (if *here { Taker::Picker } else { Taker::Desktop }, *effect, *here),
                    None => (Taker::Desktop, None, false),
                };
                let at = self.wall_from();
                let pressed = self.everyday.pressed.take().filter(|t| t.elapsed() < std::time::Duration::from_secs(3)).unwrap_or_else(std::time::Instant::now);
                let id = self.wall.change_at(crate::wall::Change { path: file.clone(), taker, quick: c.quick, at, effect, screens: c.screens.clone() }, pressed);
                if here {
                    self.island.show(Show::WallPick(WallShow::Chosen { id, path: file }));
                }
                self.everyday.pending.insert(id, c);
                // Old ones whose landing never came.
                if self.everyday.pending.len() > 32
                    && let Some(&oldest) = self.everyday.pending.keys().min()
                {
                    self.everyday.pending.remove(&oldest);
                }
            }
        }
    }

    /// The wall thread says change `id` landed showing `path`.
    pub(super) fn everyday_landed(&mut self, id: u64, path: &str) {
        let c = match self.everyday.pending.remove(&id) {
            Some(c) => c,
            None => {
                // A change made elsewhere (the picker, an action): what is it?
                let key = crate::everyday::video::original_of_still(path).unwrap_or_else(|| crate::wall::bake::original(path));
                if key.is_empty() {
                    return;
                }
                let kind = Entry::kind_of_key(&key).unwrap_or(Kind::Still);
                let name = match key.strip_prefix("we:") {
                    Some(id) => crate::wallpaper::engine_still::title_of(id).unwrap_or_else(|| key.clone()),
                    None => Entry::of_file(std::path::Path::new(&key), kind).name,
                };
                Change { key, kind, file: Some(path.to_string()), screens: None, quick: false, name, set: String::new(), source: kind.source().into(), back: false, picked: None }
            }
        };
        if c.kind == Kind::Video {
            self.video_play(c.screens.as_deref(), &c.key);
        } else {
            // A picture landed where a video played (the picker's change on
            // a screen, say): the video goes.
            self.video_stop(c.screens.as_deref());
        }
        self.everyday_shown(&c);
        self.everyday_menu();
    }

    /// Tells the thread what's shown, and you, quietly.
    fn everyday_shown(&mut self, c: &Change) {
        let shown = Shown { key: c.key.clone(), name: c.name.clone(), set: c.set.clone(), source: c.source.clone(), screens: c.screens.clone(), at: crate::wallpaper::cache::now_unix() as i64 };
        self.everyday_ask(Ask::Landed { shown, back: c.back });
        let calm = super::island_options(self.engine.config()).calm;
        let full = crate::fullscreen::taken(nightsky_win::window::front());
        // A quick run says only where it rested: the last one asked.
        let rested = !c.quick || self.everyday.pending.values().all(|p| !p.quick);
        if rested && !chip::quiet(calm, full, self.everyday.picker_open) {
            let label = chip::label(&c.name, &c.set, &c.source);
            if !label.is_empty() {
                self.island.show(Show::Chip { icon: "wallpaper".into(), label, tone: Tone::Plain });
            }
        }
    }

    // --------------------------------------------------------------- video

    fn video_play(&mut self, screens: Option<&[String]>, video: &str) {
        if let Some(k) = &self.wall_sources.live {
            k.tell(Tell::Play { screens: screens.map(<[String]>::to_vec), video: video.to_string() });
        }
    }

    fn video_stop(&mut self, screens: Option<&[String]>) {
        if let Some(k) = &self.wall_sources.live {
            k.tell(Tell::Stop(screens.map(<[String]>::to_vec)));
        }
    }

    /// `[wallpaper_video]` for the live host.
    fn live_video_settings(&mut self) {
        if let Some(k) = &self.wall_sources.live {
            k.tell(Tell::Video(Box::new(self.engine.config().wallpaper_video.clone())));
        }
    }
}

/// Whether Win+W is Project Night Sky's: its switch is on and Project Night Sky isn't paused. (A
/// game holding the screen has it back in the hook itself.)
fn wall_key_on(config: &nightsky_engine::Config, paused: bool) -> bool {
    config.wallpaper.win_w && !paused
}

/// How long a dock's press marks where the next change starts from.
const FROM_FOR: std::time::Duration = std::time::Duration::from_secs(3);

/// Wallpaper Engine writes `config.json` a few times for one change: its
/// writes are gathered this long before the dock looks.
const ENGINE_GATHER: std::time::Duration = std::time::Duration::from_millis(300);

/// Tells the app each time Wallpaper Engine's `config.json` is written anew,
/// as it is when you choose or close a wallpaper in Wallpaper Engine itself.
/// False when Wallpaper Engine isn't installed.
fn watch_engine_config() -> bool {
    let Some(config) = crate::wallpaper::engine_still::install().map(|i| i.config()) else { return false };
    watch_written(config, || super::post_to_app(super::WM_APP_ENGINE_CONFIG))
}

/// Calls `wake` each time `file` is written anew, its writes gathered for
/// [`ENGINE_GATHER`], for the daemon's life. The thread sleeps on the
/// folder's change notification, so it costs nothing in between; another
/// file written in the folder (a log) wakes nobody.
fn watch_written(file: std::path::PathBuf, wake: impl Fn() + Send + 'static) -> bool {
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::Storage::FileSystem::{FILE_NOTIFY_CHANGE_LAST_WRITE, FindFirstChangeNotificationW, FindNextChangeNotification};
    use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
    let Some(dir) = file.parent().map(std::path::Path::to_path_buf) else { return false };
    // SAFETY: a plain call; the handle is the watching thread's for good.
    let Ok(change) = (unsafe { FindFirstChangeNotificationW(&windows::core::HSTRING::from(dir.as_os_str()), false, FILE_NOTIFY_CHANGE_LAST_WRITE) }) else { return false };
    let raw = change.0 as isize;
    std::thread::Builder::new()
        .name("nightsky-we-config".into())
        .stack_size(64 * 1024)
        .spawn(move || {
            let change = HANDLE(raw as *mut _);
            let written = || std::fs::metadata(&file).and_then(|m| m.modified()).ok();
            let mut last = written();
            // SAFETY: the handle is this thread's alone, for the daemon's life.
            while unsafe { WaitForSingleObject(change, INFINITE) } == WAIT_OBJECT_0 {
                std::thread::sleep(ENGINE_GATHER);
                // SAFETY: as above.
                if unsafe { FindNextChangeNotification(change) }.is_err() {
                    break;
                }
                let now = written();
                if now != last {
                    last = now;
                    wake();
                }
            }
        })
        .is_ok()
}

impl App {
    /// Wallpaper Engine's `config.json` was written: you may have chosen
    /// another wallpaper in Wallpaper Engine, so the dock looks again.
    pub(super) fn on_engine_config(&mut self) {
        // The wall reads what it plays where again, for the next change.
        self.wall.engine_changed();
        self.engine_plays_anew();
    }

    /// What Wallpaper Engine plays may be another now (chosen in it, or it
    /// started or stopped): the dock and the widgets look again.
    pub(super) fn engine_plays_anew(&mut self) {
        self.everyday_menu();
        self.desk.repaint();
    }

    /// What the dock shows of the wallpaper: its small picture, its name,
    /// and what its menu offers. Read again when one lands, rotation or
    /// the set in use changes, or Wallpaper Engine's choice changes.
    pub(super) fn everyday_menu(&mut self) {
        let config = self.engine.config();
        let status = self.everyday.service.as_ref().map(Service::status).unwrap_or_default();
        // Wallpaper Engine's item over whatever Windows shows.
        let item = crate::wallpaper::engine_still::playing_on(None);
        let key = item.clone().or_else(crate::wall::current).unwrap_or_default();
        let (thumb, name) = match key.strip_prefix("we:") {
            Some(id) => {
                let found = crate::wallpaper::engine_still::install().and_then(|i| crate::wallpaper::engine::read_item(&i, id));
                let preview = found.as_ref().and_then(|i| i.preview.as_ref()).map(|p| p.display().to_string());
                // A preview Windows can't make a picture of (a gif): the still Windows shows.
                let thumb = preview.filter(|p| !p.to_ascii_lowercase().ends_with(".gif")).or_else(crate::wall::current_file).unwrap_or_default();
                (thumb, found.map(|i| i.title).filter(|t| !t.is_empty()).unwrap_or_else(|| "Wallpaper Engine".into()))
            }
            None => {
                let name = std::path::Path::new(&key).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                (crate::wall::current_file().unwrap_or_default(), name)
            }
        };
        let menu = crate::island::WallMenu {
            thumb,
            name,
            key,
            sets: config.wallpaper_sets.iter().map(|s| s.name.clone()).collect(),
            set: status["set"].as_str().unwrap_or_default().to_string(),
            kept: !status["kept"].is_null(),
        };
        if menu != self.everyday.menu {
            self.everyday.menu = menu;
            self.dock_status();
        }
    }

    /// A wallpaper action from the dock, `x` of the way along the screen:
    /// the change it makes starts there.
    pub(super) fn wallpaper_from_dock(&mut self, action: &str, x: f32) {
        self.everyday.from = Some(((x.clamp(0.0, 1.0), 0.97), std::time::Instant::now()));
        match nightsky_engine::Action::parse(action) {
            Ok(a) => {
                if let super::actions::Ran::Failed(why) = self.run(a, None) {
                    self.island.show(Show::Failed { label: "Wallpaper".into(), reason: why });
                }
            }
            Err(why) => crate::log::warn(format!("dock: {why}")),
        }
    }

    /// Where the next change starts from, when the dock just asked for it.
    pub(super) fn wall_from(&mut self) -> Option<(f32, f32)> {
        self.everyday.from.take().filter(|(_, at)| at.elapsed() < FROM_FOR).map(|(p, _)| p)
    }

    /// Shows a wallpaper where it's from: a picture in its folder, a
    /// Wallpaper Engine item in the Workshop (or its own folder, when it's yours).
    pub(super) fn show_wallpaper(&self, key: &str) {
        if let Some(id) = key.strip_prefix("we:") {
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
                nightsky_win::shell::open(&format!("steam://url/CommunityFilePage/{id}"));
            } else if let Some(folder) = crate::wallpaper::engine_still::install().and_then(|i| crate::wallpaper::engine::read_item(&i, id)).and_then(|i| i.project.parent().map(std::path::Path::to_path_buf)) {
                nightsky_win::shell::open(&folder.display().to_string());
            }
            return;
        }
        if std::path::Path::new(key).is_file() {
            nightsky_win::shell::show_in_folder(key);
        }
    }

    /// The picker chose a Lively item: it's history now (Lively never says
    /// it landed), and a video on those screens stops.
    pub(super) fn everyday_live_chosen(&mut self, key: &str, screens: Option<&[String]>) {
        self.video_stop(screens);
        let kind = Entry::kind_of_key(key).unwrap_or(Kind::Engine);
        let shown = Shown { key: key.to_string(), name: key.to_string(), set: String::new(), source: kind.source().into(), screens: screens.map(<[String]>::to_vec), at: crate::wallpaper::cache::now_unix() as i64 };
        self.everyday_ask(Ask::Landed { shown, back: false });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// Waits up to `limit` for `n` wakes; the count at the end.
    fn wait_for(count: &AtomicUsize, n: usize, limit: Duration) -> usize {
        let end = Instant::now() + limit;
        while count.load(Ordering::Acquire) < n && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        count.load(Ordering::Acquire)
    }

    #[test]
    fn win_w_is_taken_with_its_switch_on_and_nightsky_running() {
        let mut config = nightsky_engine::Config::defaults();
        assert!(super::wall_key_on(&config, false) && !super::wall_key_on(&config, true));
        config.wallpaper.win_w = false;
        assert!(!super::wall_key_on(&config, false));
    }

    #[test]
    fn a_file_written_anew_wakes_the_app_once_and_its_neighbours_do_not() {
        let dir = std::env::temp_dir().join(format!("nightsky-we-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.json");
        std::fs::write(&config, "{}").unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        assert!(super::watch_written(config.clone(), move || {
            seen.fetch_add(1, Ordering::AcqRel);
        }));
        std::thread::sleep(Duration::from_millis(100));
        // A log beside it: nothing.
        std::fs::write(dir.join("log.txt"), "a line").unwrap();
        assert_eq!(wait_for(&count, 1, Duration::from_millis(900)), 0, "another file");
        // One change written three times, as Wallpaper Engine does: one wake.
        for text in ["{\"a\":1}", "{\"a\":2}", "{\"a\":3}"] {
            std::fs::write(&config, text).unwrap();
            std::thread::sleep(Duration::from_millis(30));
        }
        assert_eq!(wait_for(&count, 1, Duration::from_secs(3)), 1, "written anew");
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(count.load(Ordering::Acquire), 1, "one change, one wake");
        std::fs::write(&config, "{\"a\":4}").unwrap();
        assert_eq!(wait_for(&count, 2, Duration::from_secs(3)), 2, "the next change");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// On the real Wallpaper Engine (one screen, `NIGHTSKY_WALL_LIVE`): a
    /// wallpaper chosen in it wakes the app, and what the dock then reads is
    /// that wallpaper; then yours is chosen again, and read back too.
    #[test]
    #[ignore]
    fn live_a_wallpaper_chosen_in_wallpaper_engine_reaches_the_dock() {
        use crate::wallpaper::{engine, engine_still};
        if std::env::var_os("NIGHTSKY_WALL_LIVE").is_none() {
            return;
        }
        // SAFETY: COM for the wallpaper object on this test thread.
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let Some(install) = engine::Install::find() else { return };
        let screens = nightsky_win::wallpaper::monitors();
        if !engine::running() || screens.len() != 1 {
            println!("not run: Wallpaper Engine isn't running, or more than one screen");
            return;
        }
        let user = nightsky_win::process::user().map(|u| u.rsplit('\\').next().unwrap_or_default().to_string());
        let state = std::fs::read_to_string(install.config()).ok().and_then(|t| engine::parse_config(&t, user.as_deref())).expect("config.json reads");
        let location = engine::location_for(&state, &screens[0].id, 1).expect("the screen's place");
        let was = state.selected.get(&location).and_then(|f| engine::item_at(f));
        let items = engine::Library::default().refresh(&install);
        let other = items.iter().find(|i| i.kind.eq_ignore_ascii_case("scene") && was.as_ref().is_none_or(|w| w.id != i.id)).expect("another scene").clone();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        assert!(super::watch_written(install.config(), move || {
            seen.fetch_add(1, Ordering::AcqRel);
        }));
        let t = Instant::now();
        engine::send(&install, &engine::Control::Open { project: other.project.clone(), location: location.clone() }).expect("open");
        let woke = wait_for(&count, 1, Duration::from_secs(6));
        let woke_ms = t.elapsed().as_millis();
        let read = engine_still::playing_on(None);
        let t = Instant::now();
        let asked_back = match &was {
            Some(item) => engine::send(&install, &engine::Control::Open { project: item.project.clone(), location: location.clone() }).is_ok(),
            None => engine::send(&install, &engine::Control::Close { location: location.clone() }).is_ok(),
        };
        let woke_back = wait_for(&count, woke + 1, Duration::from_secs(6));
        let back_ms = t.elapsed().as_millis();
        let read_back = engine_still::playing_on(None);
        println!("chosen {}: woke {woke} after {woke_ms} ms, the dock reads {read:?}; yours asked back {asked_back}: woke {woke_back} after {back_ms} ms, the dock reads {read_back:?}", other.id);
        assert_eq!(read_back, was.as_ref().map(|w| format!("we:{}", w.id)), "yours is back");
        assert!(woke >= 1 && woke_back > woke, "each choice woke the app");
        assert_eq!(read, Some(format!("we:{}", other.id)), "the dock read the one chosen");
    }
}
