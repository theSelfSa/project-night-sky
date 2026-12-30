//! The wallpaper picker, from the app's side: opening it with what it
//! shows, and carrying what's chosen there to the wall thread and back.

use nightsky_engine::Hand;
use nightsky_theme::WallPicker;

use super::App;
use super::actions::Ran;
use crate::island::{Goal, Show, WallHeld, WallItem, WallOpening, WallSaid, WallShow, WallSource};
use crate::wall::machine::Taker;
use crate::wallpaper::Ask;
use crate::wallpaper::engine_still::Source as Still;

/// How long the picker waits for Wallpaper Engine's library.
const LIBRARY_WAIT: std::time::Duration = std::time::Duration::from_secs(4);
/// How long the look takes to go over to a new wallpaper's, and how far
/// before the change ends it starts (in ms): as skwd's does.
const LOOK_MS: u32 = 320;
const LOOK_BEFORE_MS: f64 = 120.0;
/// How long the first list waits, once the folders are read, for the sets
/// and that library (both a few ms when their threads aren't busy).
const FIRST_WAIT: std::time::Duration = std::time::Duration::from_millis(120);

/// The style the picker opens with: the one chosen, skwd-wall's slices
/// (Slant) unset; or with "random" one of `among` (none named: of all),
/// never the one before. No theme picks it.
fn style_for(chosen: Option<&str>, among: &[String], before: Option<WallPicker>, dice: u64) -> WallPicker {
    let chosen = chosen.map(str::trim).unwrap_or_default();
    if chosen != "random" {
        return WallPicker::parse(chosen).unwrap_or(WallPicker::Slant);
    }
    let mut of: Vec<WallPicker> = Vec::new();
    for s in among.iter().filter_map(|n| WallPicker::parse(n)) {
        if !of.contains(&s) {
            of.push(s);
        }
    }
    if of.is_empty() {
        of = WallPicker::ALL.to_vec();
    }
    if of.len() > 1 {
        of.retain(|s| Some(*s) != before);
    }
    of[(dice % of.len() as u64) as usize]
}

/// A number no one can foresee, from the hasher's own random seed.
fn dice() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

/// Seconds since 1970 a file was last written (0: not known).
fn modified(p: &std::path::Path) -> u64 {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

/// The picker's item for a picture in the folders (or the online cache).
pub(super) fn item(p: &std::path::Path, source: WallSource) -> WallItem {
    WallItem {
        path: p.display().to_string(),
        name: p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        folder: p.parent().and_then(|f| f.file_name()).map(|f| f.to_string_lossy().to_string()).unwrap_or_default(),
        colour: None,
        modified: modified(p),
        source,
        thumb: None,
        plays: None,
    }
}

/// The pictures the online sources downloaded, and those kept.
fn online() -> Vec<WallItem> {
    let cache = crate::wallpaper::cache::Cache::new(crate::wallpaper::root());
    let mut out: Vec<WallItem> = cache.items().iter().map(|i| item(&i.path, WallSource::Online)).collect();
    if let Ok(kept) = std::fs::read_dir(cache.kept()) {
        out.extend(kept.flatten().map(|e| e.path()).filter(|p| p.is_file() && nightsky_win::wallpaper::is_picture(p)).map(|p| item(&p, WallSource::Online)));
    }
    out.retain(|i| nightsky_win::wallpaper::is_picture(std::path::Path::new(&i.path)));
    out
}

/// Wallpaper Engine's library, as items `we:<id>`, from its JSON for Settings.
fn engine_items(library: &serde_json::Value) -> Vec<WallItem> {
    library["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let id = i["id"].as_str().filter(|s| !s.is_empty())?;
            let still = Still::from_json(i);
            Some(WallItem {
                path: format!("we:{id}"),
                name: i["title"].as_str().unwrap_or(id).to_string(),
                folder: "Wallpaper Engine".into(),
                colour: i["scheme"].as_str().and_then(|s| u32::from_str_radix(s.trim_start_matches('#'), 16).ok()),
                modified: 0,
                source: WallSource::Engine,
                // Its still: the small preview only until a full-size one is made.
                thumb: still.as_ref().and_then(Still::path).map(|p| p.display().to_string()),
                plays: still.as_ref().and_then(Still::video).map(|p| p.display().to_string()),
            })
        })
        .collect()
}

/// How many of an open picker's items pose, those nearest its focus first.
const POSE_MOST: usize = 24;

/// The items without a full-size still pose for one, the one in use first
/// and the others by how near its card theirs is; each card takes its own
/// as it's made.
fn pose(list: &[WallItem], in_use: Option<&str>, island: &crate::island::Island) {
    let at = list.iter().position(|i| Some(i.path.as_str()) == in_use).unwrap_or(0);
    let mut near: Vec<usize> = (0..list.len()).collect();
    near.sort_by_key(|i| i.abs_diff(at));
    let ids: Vec<String> = near.into_iter().take(POSE_MOST).filter_map(|i| list[i].path.strip_prefix("we:")).map(str::to_string).collect();
    let island = island.clone();
    crate::wallpaper::pose::ask(ids, Some(std::sync::Arc::new(move |path| island.show(Show::WallPick(WallShow::Again(path))))), None);
}

/// The card of the Wallpaper Engine item in use (`current`, `we:<id>`), read
/// from its own folder: it stands in until the library comes. None when its
/// items aren't shown, or the library would leave it out.
fn stand_in(current: &str, settings: &nightsky_engine::wall_config::EngineSettings) -> Option<WallItem> {
    use crate::wallpaper::{engine, engine_still};
    let id = current.strip_prefix("we:").filter(|_| settings.show)?;
    let item = engine::read_item(&engine_still::install()?, id)?;
    stand_in_of(&item, settings)
}

fn stand_in_of(item: &crate::wallpaper::engine::Item, settings: &nightsky_engine::wall_config::EngineSettings) -> Option<WallItem> {
    if !settings.show || item.rating > crate::wallpaper::engine::rating_limit(settings.rating) {
        return None;
    }
    let scheme = item.scheme.map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]));
    engine_items(&serde_json::json!({ "items": [{ "id": item.id, "title": item.title, "kind": item.kind, "preview": item.preview.as_ref().map(|p| p.to_string_lossy()), "file": item.file.as_ref().map(|p| p.to_string_lossy()), "scheme": scheme }] })).pop()
}

/// The picker's first list: the files, then Wallpaper Engine's library when
/// it's here already, else only its item in use.
fn first_list(files: &[WallItem], library: Option<&[WallItem]>, stand_in: Option<WallItem>) -> Vec<WallItem> {
    let mut out = files.to_vec();
    match library {
        Some(l) => out.extend_from_slice(l),
        None => out.extend(stand_in),
    }
    out
}

/// Lively's library, as items `lively:<id>`, while Lively runs: it shows them.
fn lively_items() -> Vec<WallItem> {
    if crate::wallpaper::lively::find_exe().is_none() || !crate::wallpaper::lively::running() {
        return Vec::new();
    }
    crate::wallpaper::lively::library()
        .into_iter()
        .map(|i| WallItem {
            path: format!("lively:{}", i.id),
            name: i.title,
            folder: "Lively".into(),
            colour: None,
            modified: modified(&i.folder),
            source: WallSource::Lively,
            thumb: i.preview.map(|p| p.display().to_string()),
            plays: None,
        })
        .collect()
}

/// The everyday thread's answer for the picker, as the picker takes it.
fn picker_sets(v: &serde_json::Value) -> WallShow {
    let text = |v: &serde_json::Value| v.as_str().map(str::to_string);
    let sets = v["sets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            Some(crate::island::wallpick::pick::PickSet {
                name: text(&s["name"])?,
                members: s["members"].as_array().into_iter().flatten().filter_map(|m| m.as_str().map(crate::everyday::library::norm)).collect(),
            })
        })
        .collect();
    let hidden = v["hidden"].as_array().into_iter().flatten().filter_map(text).collect();
    let ticked = v["ticked"].as_array().into_iter().flatten().filter_map(text).collect();
    WallShow::Sets { sets, hidden, ticked }
}

/// The screen the picker opens on: the one the window in front is on.
fn screen() -> isize {
    nightsky_win::window::front().map_or_else(nightsky_win::window::main_screen, nightsky_win::window::monitor_of)
}

/// Where Wallpaper Engine item `id`'s still is, as the wall names it for a
/// change into the item (its facts' `target`). Only named, never made here:
/// the card's picture made it as the card showed; not made yet, a file that
/// isn't there is skipped.
fn engine_still_of(id: &str) -> Option<String> {
    use crate::wallpaper::{engine, engine_still};
    let item = engine::read_item(&engine_still::install()?, id)?;
    engine_still::path(&engine_still::Source::of(&item)).map(|p| p.display().to_string())
}

/// The shell's id for a screen (`HMONITOR`), by where it is.
fn screen_id(monitor: isize) -> Option<String> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: a plain query into a sized struct.
    if !unsafe { GetMonitorInfoW(HMONITOR(monitor as _), &mut info) }.as_bool() {
        return None;
    }
    let r = info.rcMonitor;
    nightsky_win::wallpaper::monitors().into_iter().find(|m| m.rect.0 == r.left && m.rect.1 == r.top).map(|m| m.id)
}

/// How long the page's Edit layout waits for its picture to show.
const DESK_EDIT_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

impl App {
    /// Opens the picker (or puts it away, from a key, when it's open): it
    /// comes up at once, and the pictures follow once the folders are read.
    pub(super) fn wall_pick(&mut self) -> Ran {
        self.wall_pick_held(None)
    }

    /// The picker, or (`hold`: its number, and forward or back) the switcher
    /// held on Win+W.
    pub(super) fn wall_pick_held(&mut self, hold: Option<(u32, i32)>) -> Ran {
        let style = {
            let w = &self.engine.config().wallpaper;
            style_for(w.picker.as_deref(), &w.pickers, self.everyday.style, dice())
        };
        self.everyday.style = Some(style);
        let config = self.engine.config();
        let transitions = crate::wall::effects::offered();
        // A focused video moves on its card, unless motion is calmed or power saved.
        let moving = config.wallpaper_video.previews && !super::island_options(config).calm && crate::island::windows_animates() && !nightsky_win::power::saver_on();
        let screen = screen();
        // What plays there: a Wallpaper Engine item over whatever Windows shows.
        let current = crate::wallpaper::engine_still::playing_on(screen_id(screen).as_deref()).or_else(|| crate::wall::current().map(|c| crate::everyday::video::original_of_still(&c).unwrap_or(c)));
        let engine_on = crate::wallpaper::engine::running();
        let hold = hold.map(|(id, by)| WallHeld { id, by, engine: engine_on });
        let (in_use, engine_settings) = (current.clone(), config.wallpaper_engine.clone());
        let opening = WallOpening { screen, current, style, transitions, moving, close_after: config.wallpaper.close_after_choosing, hold };
        self.island.show(Show::WallPick(WallShow::Open(Box::new(opening))));
        let (folders, island) = (crate::launch::every_wallpaper_folder(&config.launch, &config.wallpaper_sources), self.island.clone());
        let chosen = crate::launch::wallpapers_chosen(&config.launch, &config.wallpaper_sources);
        // Wallpaper Engine's items are there to choose while it runs.
        let asker = self.wall_sources.service.as_ref().filter(|_| engine_on).map(crate::wallpaper::Service::asker);
        let everyday = self.everyday.service.as_ref().map(crate::everyday::Service::asker);
        let _ = std::thread::Builder::new().name("nightsky-wallpick-list".into()).spawn(move || {
            // The sets and Wallpaper Engine's library are in memory on their
            // threads: asked for first, they're back while the folders are read.
            let sets = everyday.and_then(|tx| {
                let (back, answer) = std::sync::mpsc::channel();
                let reply: crate::everyday::Reply = Box::new(move |v| {
                    let _ = back.send(v);
                });
                tx.send(crate::everyday::Ask::Query { message: serde_json::json!({ "do": "picker" }), reply }).ok().map(|()| answer)
            });
            let library = asker.and_then(|tx| {
                let (back, answer) = std::sync::mpsc::channel();
                let reply: crate::wallpaper::Reply = Box::new(move |v| {
                    let _ = back.send(v);
                });
                tx.send(Ask::EngineLibrary { screen: None, reply }).ok().map(|()| answer)
            });
            let mut items: Vec<WallItem> = crate::launch::wallpaper_files(&folders).iter().map(|p| item(p, WallSource::Folders)).collect();
            // A video shows as its first frame: those made already at once,
            // the rest once made.
            let mut unmade = Vec::new();
            for (k, it) in items.iter_mut().enumerate() {
                let p = std::path::Path::new(&it.path);
                if crate::everyday::library::is_video(p) {
                    match crate::everyday::video::made_still(p) {
                        Some(s) => it.thumb = Some(s.display().to_string()),
                        None => unmade.push(k),
                    }
                }
            }
            items.extend(online());
            // No folder of yours and no Wallpaper Engine: pictures there are anyway.
            if library.is_none() {
                fill(&mut items, chosen);
            }
            // The answers are normally there by now: the first list is then
            // the whole one, with nothing hidden flashing past.
            let by = std::time::Instant::now() + FIRST_WAIT;
            let soon = || by.saturating_duration_since(std::time::Instant::now());
            let mut sets = sets.map(|rx| (rx.recv_timeout(soon()).ok(), rx));
            let mut library = library.map(|rx| (rx.recv_timeout(soon()).ok(), rx));
            if let Some((Some(v), _)) = &sets {
                island.show(Show::WallPick(picker_sets(v)));
            }
            let known = library.as_ref().and_then(|(v, _)| v.as_ref()).map(engine_items);
            // It runs, with nothing in it yet.
            if known.as_ref().is_some_and(Vec::is_empty) {
                fill(&mut items, chosen);
            }
            // Wallpaper Engine's late: its item in use has its card already.
            let stand_in = if known.is_none() && library.is_some() { in_use.as_deref().and_then(|c| stand_in(c, &engine_settings)) } else { None };
            island.show(Show::WallPick(WallShow::Items(first_list(&items, known.as_deref(), stand_in.clone()))));
            if let Some((v @ None, rx)) = &mut sets {
                *v = rx.recv_timeout(LIBRARY_WAIT * 2).ok();
                if let Some(v) = v {
                    island.show(Show::WallPick(picker_sets(v)));
                }
            }
            if let Some(list) = &known {
                pose(list, in_use.as_deref(), &island);
            }
            let late = known.is_none();
            if let Some((v @ None, rx)) = &mut library {
                *v = rx.recv_timeout(LIBRARY_WAIT).ok();
            }
            let engine = known.or_else(|| library.and_then(|(v, _)| v).as_ref().map(engine_items));
            let lively = lively_items();
            let mut changed = !lively.is_empty() || (late && engine.as_ref().is_some_and(|e| !e.is_empty() || stand_in.is_some()));
            // Never answered: the one in use keeps its card.
            let engine = engine.unwrap_or_else(|| stand_in.into_iter().collect());
            if late && engine.is_empty() {
                changed |= fill(&mut items, chosen);
            }
            if late {
                pose(&engine, in_use.as_deref(), &island);
            }
            for k in unmade {
                if let Ok(s) = crate::everyday::video::first_frame_still(std::path::Path::new(&items[k].path)) {
                    items[k].thumb = Some(s.display().to_string());
                    changed = true;
                }
            }
            if changed {
                items.extend(lively);
                items.extend(engine);
                island.show(Show::WallPick(WallShow::Items(items)));
            }
        });
        self.everyday_picker(true);
        if hold.is_none() && self.engine.hand() == Hand::Dial {
            self.nav_enter(Goal::Wall);
        }
        Ran::Shown
    }

    /// What the picker said.
    pub(super) fn on_wall_pick(&mut self, said: WallSaid) {
        match said {
            WallSaid::Set { path, screens, .. } if path.starts_with("lively:") => {
                self.everyday_live_chosen(&path, screens.as_deref());
                self.wall_pick_live(&path, screens)
            }
            // A video: its first frame is made on the everyday thread, then
            // the change comes back to be made like a picture's.
            WallSaid::Set { path, effect, screens, here } if crate::everyday::library::is_video(std::path::Path::new(&path)) => {
                self.everyday_ask(crate::everyday::Ask::Video { path, screens, picked: crate::everyday::Picked { effect, here } });
            }
            // A picture, or a Wallpaper Engine item (`we:<id>`): the wall plays
            // the transition into the item's still and holds until the item draws.
            WallSaid::Set { path, effect, screens, here } => {
                // A change on other screens than the picker's has nothing
                // here to hand over to: its cover waits for Windows.
                let taker = if here { Taker::Picker } else { Taker::Desktop };
                let id = self.wall.change(crate::wall::Change { path: path.clone(), taker, quick: false, at: None, effect, screens });
                if here {
                    self.island.show(Show::WallPick(WallShow::Chosen { id, path }));
                }
            }
            WallSaid::Taken(id) => self.wall.taken(id),
            // The card in focus is made ready, so Enter changes at once; a
            // Wallpaper Engine item by its still, what the change plays into.
            // Those beside it too, so the next card is ready as the focus moves.
            WallSaid::Focused { path, around } => {
                let files: Vec<String> = std::iter::once(path)
                    .chain(around)
                    .filter_map(|p| match p.strip_prefix("we:") {
                        Some(id) => engine_still_of(id),
                        None => Some(p),
                    })
                    .filter(|f| nightsky_win::wallpaper::is_picture(std::path::Path::new(f)) && std::path::Path::new(f).is_file())
                    .collect();
                if !files.is_empty() {
                    self.wall.prepare(files);
                }
            }
            WallSaid::Order(keys) => self.everyday_ask(crate::everyday::Ask::Order(keys)),
            WallSaid::Folder { owner } => drop(self.wallpaper_folder(owner)),
            WallSaid::Preview(ask) => {
                let id = self.wall.preview(*ask);
                self.island.show(Show::WallPick(WallShow::Previewing(id)));
            }
            WallSaid::PreviewEnd => self.wall.preview_end(),
            WallSaid::Hide { path, on } => self.everyday_ask(if on { crate::everyday::Ask::Hide(path) } else { crate::everyday::Ask::Unhide(path) }),
            WallSaid::AddTo { path, set, add } => self.everyday_ask(crate::everyday::Ask::Pick { set, key: path, add }),
            WallSaid::Tick { path, on } => self.everyday_ask(crate::everyday::Ask::Pick { set: crate::everyday::TICKED.into(), key: path, add: on }),
            WallSaid::ShowInFolder(path) => self.show_wallpaper(&path),
            // The widgets' layout belongs to the picture shown: the picker set
            // it, and the editor opens once it lands.
            WallSaid::EditDesk { path } => self.desk_edit_on = Some((path, std::time::Instant::now() + DESK_EDIT_WAIT)),
            WallSaid::Cutout { path, choose, owner } => self.wall_cutout(path, choose, owner),
            WallSaid::Walk(by) => {
                let op = || if by > 0 { crate::everyday::Op::Next } else { crate::everyday::Op::Previous };
                for _ in 0..by.unsigned_abs() {
                    let _ = self.everyday_op(op());
                }
            }
            WallSaid::Over(id) => self.wall_hold_over(id),
            WallSaid::Closed => self.wall_picker_over(),
        }
    }

    /// The picker's U (choose a cutout of this picture's subject: a
    /// transparent PNG, from Windows' Open dialog over the picker) and
    /// Delete (forget it). The dialog and the cutout's work run on a thread
    /// of their own (a modal dialog on the work thread would hold its jobs);
    /// how it went shows on the island, and the picture is made ready again
    /// with its new mask.
    fn wall_cutout(&mut self, path: String, choose: bool, owner: Option<isize>) {
        let wall = self.wall.clone();
        let _ = std::thread::Builder::new().name("nightsky-cutout-pick".into()).spawn(move || {
            // SAFETY: COM for Windows' Open dialog and the cutout's reading on this thread.
            let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
            let png = if choose {
                // Cancelled: nothing changes.
                let Some(png) = nightsky_win::apps::pick_png("Cutout of this wallpaper's subject (a transparent PNG)", owner) else { return };
                Some(std::path::PathBuf::from(png))
            } else {
                None
            };
            let last = crate::desk::cutout::settle(crate::desk::cutout::Target::Picture(path.clone()), png.as_deref());
            let done = match last.error {
                Some(reason) => super::work::Done::Failed { label: "Cutout".into(), reason },
                None if !last.changed => super::work::Done::Did { icon: "wallpaper".into(), label: "No cutout to forget".into() },
                None => super::work::Done::Did { icon: "wallpaper".into(), label: (if choose { "Cutout kept" } else { "Cutout forgotten" }).into() },
            };
            super::work::report(Some(done));
            if last.changed {
                wall.prepare(vec![path]);
            }
        });
    }

    /// A Lively item chosen: it plays through Lively, on the screens asked
    /// for (no transition: Lively draws it). Wallpaper Engine's go through
    /// the wall, with a transition.
    fn wall_pick_live(&mut self, path: &str, screens: Option<Vec<String>>) {
        let Some(service) = self.wall_sources.service.as_ref() else { return };
        let quiet = || -> crate::wallpaper::Reply { Box::new(|_| {}) };
        if let Some(id) = path.strip_prefix("lively:") {
            let list = screens.unwrap_or_else(|| nightsky_win::wallpaper::monitors().into_iter().map(|m| m.id).collect());
            for s in list {
                service.ask(Ask::LivelyOpen { id: id.into(), screen: s, reply: quiet() });
            }
        }
    }

    /// Lively's wallpaper on the screens changing goes under the change: at
    /// rest it would lie over the one just chosen.
    fn lively_goes(&self, shown: &[crate::wall::Shown]) {
        let Some(service) = self.wall_sources.service.as_ref().filter(|_| !shown.is_empty() && crate::wallpaper::lively::find_exe().is_some()) else { return };
        let all = shown.len() >= nightsky_win::wallpaper::monitors().len();
        let screens = if all { vec![None] } else { shown.iter().map(|s| Some(s.screen.clone())).collect() };
        for screen in screens {
            service.ask(Ask::LivelyClose { screen, reply: Box::new(|_| {}) });
        }
    }

    /// A change everyday use decided on, to Wallpaper Engine or Lively: it
    /// goes the way the picker's own does.
    pub(super) fn wall_pick_live_from_everyday(&mut self, path: &str, screens: Option<Vec<String>>) {
        self.wall_pick_live(path, screens);
    }

    /// What the wall thread said, on this thread.
    pub(super) fn on_wall(&mut self, says: crate::wall::Says) {
        match says {
            crate::wall::Says::Started { seconds, main, path, shown, .. } => {
                self.lively_goes(&shown);
                self.island.show(Show::WallPick(WallShow::Changing { seconds }));
                // The widgets ride the change, reading the new picture now.
                self.desk.started(seconds, path, shown);
                // A look that follows the wallpaper goes over as the change
                // ends, as skwd's does.
                let look = crate::vibe::look(self.engine.config());
                if main && look.follows_wallpaper() {
                    let after = (seconds * 1000.0 - LOOK_BEFORE_MS).clamp(0.0, 10_000.0) as u32;
                    self.island.show(Show::LookTurns { to: Box::new(crate::paths::looks(self.engine.config())), after, ms: LOOK_MS });
                }
            }
            crate::wall::Says::Landed { id, path } => {
                self.desk.landed();
                if let Some((want, until)) = self.desk_edit_on.take()
                    && std::time::Instant::now() < until
                    && crate::wall::ready::same(&want, &path)
                {
                    self.edit_widgets();
                }
                self.everyday_landed(id, &path);
                self.island.show(Show::WallPick(WallShow::Landed { path }));
                // The theme again, in the colours of the picture now shown.
                self.repaint();
            }
            crate::wall::Says::Failed { .. } => {
                self.island.show(Show::WallPick(WallShow::Unchanged));
                if crate::vibe::look(self.engine.config()).follows_wallpaper() {
                    crate::vibe::colours::turned_back();
                    self.repaint();
                }
            }
            crate::wall::Says::Engine => self.engine_plays_anew(),
            crate::wall::Says::PreviewFrame { id, pixels, width, height } => {
                let art = std::sync::Arc::new(crate::island::Art { pixels, width, height });
                self.island.show(Show::WallPick(WallShow::PreviewFrame { id, art }));
            }
        }
    }
}

/// Adds the pictures there are on this PC anyway, when `items` leaves nothing to
/// choose between ([`crate::everyday::folder::wants_spare`]). True when it did.
fn fill(items: &mut Vec<WallItem>, chosen: bool) -> bool {
    if !crate::everyday::folder::wants_spare(items.len(), chosen) {
        return false;
    }
    let had = items.first().map(|i| i.path.clone());
    let more = crate::everyday::folder::spare();
    let before = items.len();
    items.extend(more.iter().map(|p| item(p, WallSource::Folders)).filter(|i| had.as_deref().is_none_or(|h| !crate::everyday::library::same(h, &i.path))));
    items.len() > before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_style_is_the_one_chosen_or_one_of_several_never_twice() {
        use WallPicker as P;
        assert_eq!(style_for(None, &[], None, 7), P::Slant);
        assert_eq!(style_for(Some("coverflow"), &["deck".into()], Some(P::Coverflow), 7), P::Coverflow);
        assert_eq!(style_for(Some("nonsense"), &[], None, 7), P::Slant);
        // Random of all twelve: every one comes, and never the one before.
        let mut seen = std::collections::HashSet::new();
        for d in 0..60 {
            let s = style_for(Some("random"), &[], Some(P::Deck), d);
            assert_ne!(s, P::Deck);
            seen.insert(s);
        }
        assert_eq!(seen.len(), P::ALL.len() - 1);
        // Of the two ticked, they take turns; one ticked alone stays.
        let two = ["fan".to_string(), "orbit".into(), "fan".into(), "nonsense".into()];
        assert!((0..9).all(|d| style_for(Some("random"), &two, Some(P::Fan), d) == P::Orbit));
        assert!((0..9).all(|d| style_for(Some("random"), &two[..1], Some(P::Fan), d) == P::Fan));
    }

    #[test]
    fn a_focused_engine_card_names_the_still_the_change_plays_into() {
        use crate::wallpaper::{engine, engine_still};
        let item = engine::Item {
            id: "111".into(),
            title: "Rain".into(),
            kind: "scene".into(),
            project: std::path::PathBuf::from("D:/lib/111/project.json"),
            preview: Some(std::path::PathBuf::from("D:/lib/111/preview.gif")),
            rating: engine::Rating::Everyone,
            tags: Vec::new(),
            scheme: None,
            props: Vec::new(),
            file: None,
        };
        // The picker names it from the item; the wall from the facts' JSON.
        let card = engine_still::path(&engine_still::Source::of(&item));
        let change = engine_still::Source::from_json(&engine::item_json(&item)).and_then(|s| engine_still::path(&s));
        assert!(card.is_some());
        assert_eq!(card, change);
    }

    #[test]
    fn an_item_is_named_by_its_file_and_folder() {
        let i = item(std::path::Path::new("D:\\Pictures\\Coast\\Sea at dusk.jpg"), WallSource::Folders);
        assert_eq!((i.name.as_str(), i.folder.as_str()), ("Sea at dusk", "Coast"));
        assert_eq!(i.path, "D:\\Pictures\\Coast\\Sea at dusk.jpg");
        assert_eq!((i.source, i.modified), (WallSource::Folders, 0), "not on this machine: no date");
    }

    #[test]
    fn wallpaper_engine_items_play_through_it_with_their_stills() {
        let library = serde_json::json!({ "items": [
            { "id": "123", "title": "Rain", "kind": "scene", "preview": "C:\\we\\123\\preview.gif", "scheme": "#204080" },
            { "id": "456", "title": "Sea", "kind": "video", "preview": "C:\\we\\456\\preview.jpg", "file": "C:\\we\\456\\sea.mp4" },
            { "id": "", "title": "No id" },
        ]});
        let items = engine_items(&library);
        assert_eq!(items.len(), 2);
        let i = &items[0];
        assert_eq!((i.path.as_str(), i.name.as_str(), i.source, i.colour), ("we:123", "Rain", WallSource::Engine, Some(0x204080)));
        // Never the small preview itself: the still that stands for it.
        assert_eq!(crate::wallpaper::engine_still::id_of(i.picture()).as_deref(), Some("123"));
        assert_eq!((i.plays.as_deref(), items[1].plays.as_deref()), (None, Some("C:\\we\\456\\sea.mp4")), "a video plays its video");
        assert!(engine_items(&serde_json::json!({})).is_empty());
    }

    /// Wallpaper Engine's library late: its item in use still has its card,
    /// the same one the library brings, unless the library would hide it.
    #[test]
    fn the_item_in_use_stands_in_for_a_late_library() {
        use crate::wallpaper::engine;
        let mut item = engine::Item {
            id: "123".into(),
            title: "Rain".into(),
            kind: "scene".into(),
            project: std::path::PathBuf::from("D:/lib/123/project.json"),
            preview: Some(std::path::PathBuf::from("D:/lib/123/preview.gif")),
            rating: engine::Rating::Everyone,
            tags: Vec::new(),
            scheme: Some([0x20, 0x40, 0x80]),
            props: Vec::new(),
            file: None,
        };
        let mut settings = nightsky_engine::wall_config::EngineSettings::default();
        let library = engine_items(&serde_json::json!({ "items": [
            { "id": "9", "title": "Other", "preview": null, "scheme": null },
            { "id": "123", "title": "Rain", "preview": "D:/lib/123/preview.gif", "scheme": "#204080" },
        ]}));
        let card = stand_in_of(&item, &settings).expect("a card");
        let same = |a: &WallItem, b: &WallItem| (&a.path, &a.name, &a.folder, a.colour, &a.thumb) == (&b.path, &b.name, &b.folder, b.colour, &b.thumb);
        assert!(same(&card, &library[1]));
        let files = [super::item(std::path::Path::new("D:\\Pictures\\Sea.jpg"), WallSource::Folders)];
        let paths = |l: Vec<WallItem>| l.into_iter().map(|i| i.path).collect::<Vec<_>>();
        assert_eq!(paths(first_list(&files, None, Some(card.clone()))), ["D:\\Pictures\\Sea.jpg", "we:123"]);
        assert_eq!(paths(first_list(&files, Some(&library), Some(card))), ["D:\\Pictures\\Sea.jpg", "we:9", "we:123"]);
        item.rating = engine::Rating::Mature;
        assert!(stand_in_of(&item, &settings).is_none(), "over the rating: the library leaves it out");
        item.rating = engine::Rating::Everyone;
        settings.show = false;
        assert!(stand_in_of(&item, &settings).is_none(), "its items aren't shown");
    }
}
