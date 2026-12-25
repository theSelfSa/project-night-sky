use super::*;

#[test]
fn a_change_goes_to_the_screens_asked_for_that_are_still_there() {
    let all = vec!["\\\\?\\DISPLAY#A#1".to_string(), "\\\\?\\DISPLAY#B#2".to_string()];
    assert_eq!(targets(&all, None), vec![0, 1], "none named: every screen");
    assert_eq!(targets(&all, Some(&["//?/display#b#2".to_string()])), vec![1], "named in another hand");
    assert_eq!(targets(&all, Some(&["\\\\?\\DISPLAY#C#3".to_string()])), Vec::<usize>::new(), "gone since");
}

/// On the real desktop, with pictures of my own: every change plays on
/// the paper under the icons (never a window over everything), its clock
/// starts only once the first frame shows, it plays its length, the paper
/// keeps the still after, and Windows is told in the background. The
/// wallpaper, its fit, its colour and Windows' history are put back
/// after, the history last; no path is printed. Hold the screen lock and
/// set `NIGHTSKY_WALL_LIVE=1`; run from a shell with the real AppData.
#[test]
#[ignore = "live: changes the real wallpaper for a few seconds, then puts it back"]
fn live_on_the_paper() {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, IsWindowVisible};
    use windows::core::w;
    if std::env::var_os("NIGHTSKY_WALL_LIVE").is_none() {
        return;
    }
    NO_ENGINE.store(true, Ordering::Relaxed);
    // SAFETY: COM for the wallpaper object on this test thread.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let Some(saved) = Saved::take() else { return };
    let wp = saved.monitors.clone();
    let dir = std::env::temp_dir().join(format!("nightsky-wall-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (w, h) = (wp[0].rect.2.max(1) as u32, wp[0].rect.3.max(1) as u32);
    let picture = |name: &str, a: [u8; 3], b: [u8; 3]| gradient(&dir, name, (w, h), a, b);
    let one = picture("one.png", [160, 60, 20], [40, 10, 60]);
    let two = picture("two.png", [30, 120, 160], [10, 40, 20]);
    let three = picture("three.png", [90, 90, 30], [20, 20, 70]);
    let effect = std::env::var("NIGHTSKY_WALL_EFFECT").unwrap_or_else(|_| "fade".into());
    let settings = nightsky_engine::WallpaperSettings { effect: effect.clone(), effect_ms: 800, exact: "never".into(), ..Default::default() };
    let look = Look::of(&settings, &nightsky_theme::by_id("graphite"), false, true);
    let (tx, rx) = channel();
    let wall = Wall::start(look, Box::new(move |s| {
        let _ = tx.send(s);
    }));
    // The paper's windows under Progman shown, and any Project Night Sky window over everything.
    let look_now = || {
        let (mut under, mut over) = (0, 0);
        // SAFETY: looks windows up by class; nothing is changed.
        unsafe {
            if let Ok(progman) = FindWindowW(w!("Progman"), None) {
                let mut after = None;
                while let Ok(child) = FindWindowExW(Some(progman), after, w!("NightSkyDesk.wall"), None) {
                    if IsWindowVisible(child).as_bool() {
                        under += 1;
                    }
                    after = Some(child);
                }
            }
            if let Ok(top) = FindWindowW(w!("NightSky-wall"), None)
                && IsWindowVisible(top).as_bool()
            {
                over += 1;
            }
        }
        (under, over)
    };
    let wait = |want: &dyn Fn(&Says) -> bool| -> Option<(Says, Instant)> {
        let until = Instant::now() + Duration::from_secs(12);
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(s) if want(&s) => return Some((s, Instant::now())),
                Ok(Says::Failed { why, .. }) => panic!("failed: {why}"),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        None
    };
    // The paper shows Windows' picture at rest first.
    std::thread::sleep(Duration::from_millis(2500));
    let (rest_under, _) = look_now();
    let mut report = vec![format!("at rest after start: paper windows shown {rest_under} of {}", wp.len())];
    let mut ok = true;
    for (k, (path, quick)) in [(one.clone(), false), (two.clone(), false), (three.clone(), true)].into_iter().enumerate() {
        let t0 = Instant::now();
        let id = wall.change(Change { path: path.clone(), taker: Taker::Desktop, quick, at: None, effect: None, screens: None });
        let started = wait(&|s| matches!(s, Says::Started { id: i, .. } if *i == id));
        let seconds = match &started {
            Some((Says::Started { seconds, .. }, _)) => *seconds,
            _ => 0.0,
        };
        let (mut under, mut over) = (0, 0);
        let mut landed = None;
        let until = Instant::now() + Duration::from_secs(12);
        while landed.is_none() && Instant::now() < until {
            let (u, o) = look_now();
            under = under.max(u);
            over += o;
            if let Ok(Says::Landed { id: i, .. }) = rx.recv_timeout(Duration::from_millis(5))
                && i == id
            {
                landed = Some(Instant::now());
            }
        }
        let setup = started.as_ref().map_or(-1.0, |(_, at)| at.duration_since(t0).as_secs_f64() * 1000.0);
        let played = match (&started, landed) {
            (Some((_, s)), Some(l)) => l.duration_since(*s).as_secs_f64() * 1000.0,
            _ => -1.0,
        };
        std::thread::sleep(Duration::from_millis(1500));
        let (after, _) = look_now();
        let named = wp.iter().all(|m| nightsky_win::wallpaper::current_on(&m.id).is_some_and(|p| p.eq_ignore_ascii_case(&path)));
        let status = wall.status_json();
        report.push(format!(
            "change {k} ({effect}, {seconds:.2} s{}): setup {setup:.0} ms, played {played:.0} ms (status {} ms), paper shown during {under}, over everything {over}, paper kept after {after}, Windows named it {named}; steps {}",
            if quick { ", quick" } else { "" },
            status["played_ms"],
            status["steps"]
        ));
        ok &= started.is_some() && landed.is_some() && under > 0 && over == 0 && after > 0 && named && (played - seconds * 1000.0).abs() < 120.0;
    }
    // The picker's preview: it plays on the paper, over and over, ends on
    // the wallpaper as it was, and Windows hears nothing of it.
    let r = wp[0].rect;
    let middle = [(r.0 + r.2 / 2, r.1 + r.3 / 2)];
    let seen = gpu::Gpu::new().and_then(|g| capture::Watch::start(&g).map(|w| (g, w)));
    let previewed = match seen {
        Err(e) => format!("not seen ({e})"),
        Ok((gpu, mut watch)) => {
            let mut middle_for = |ms: u64| {
                let (mut all, until) = (Vec::new(), Instant::now() + Duration::from_millis(ms));
                while Instant::now() < until {
                    if let Some((c, _)) = watch.colours(&gpu, &middle) {
                        all.push(c[0]);
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                all
            };
            let off = |a: [u8; 3], b: [u8; 3]| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0);
            let before = middle_for(400).last().copied();
            wall.preview(preview::Ask { from: Some(three.clone()), to: one.clone(), effect: effects::parse("crossfade"), place: preview::Place::Screen { monitor: wp[0].id.clone(), rect: r } });
            let during = middle_for(2600);
            wall.preview_end();
            let after = middle_for(600).last().copied();
            let far = before.map_or(0, |b| during.iter().map(|c| off(*c, b)).max().unwrap_or(0));
            let home = before.zip(after).map_or(255, |(b, a)| off(a, b));
            let named = wp.iter().all(|m| nightsky_win::wallpaper::current_on(&m.id).is_some_and(|p| p.eq_ignore_ascii_case(&three)));
            ok &= far > 25 && home <= 3 && named;
            format!("moved the middle by {far} of 255, {home} off after it ended, Windows still names the wallpaper {named}")
        }
    };
    report.push(format!("preview on the paper: {previewed}"));
    drop(wall);
    std::thread::sleep(Duration::from_millis(300));
    let (back, history_back) = saved.restore();
    let _ = std::fs::remove_dir_all(&dir);
    for line in &report {
        println!("{line}");
    }
    println!("restored {back}, history restored {history_back}");
    assert!(back && history_back, "the user's wallpaper must be back");
    assert!(ok, "every change on the paper, its length, kept after, told to Windows");
}

/// The user's wallpaper as it was before a live test, to put back.
pub(crate) struct Saved {
    monitors: Vec<nightsky_win::wallpaper::Monitor>,
    pictures: Vec<(String, Option<String>)>,
    position: Option<nightsky_win::wallpaper::Position>,
    colour: Option<u32>,
    history: Vec<String>,
    /// Windows' own copy, which is what the desktop draws.
    drawn: nightsky_win::wallpaper::Transcoded,
    /// What Wallpaper Engine plays: a change to a test picture closes it.
    items: Vec<(String, std::path::PathBuf)>,
}

/// What Wallpaper Engine plays now, by its own name for the screen.
fn items_playing() -> Vec<(String, std::path::PathBuf)> {
    use crate::wallpaper::engine;
    let Some(install) = engine::Install::find().filter(|_| engine::running()) else { return Vec::new() };
    let user = nightsky_win::process::user().map(|u| u.rsplit('\\').next().unwrap_or_default().to_string());
    let state = std::fs::read_to_string(install.config()).ok().and_then(|t| engine::parse_config(&t, user.as_deref()));
    let mut items: Vec<_> = state.map(|s| s.selected.iter().filter_map(|(at, file)| Some((at.clone(), engine::item_at(file)?.project))).collect()).unwrap_or_default();
    items.sort();
    items
}

impl Saved {
    /// None (and says why) when it couldn't be put back exactly.
    pub(crate) fn take() -> Option<Self> {
        let monitors = nightsky_win::wallpaper::monitors();
        assert!(!monitors.is_empty());
        let pictures: Vec<(String, Option<String>)> = monitors.iter().map(|m| (m.id.clone(), nightsky_win::wallpaper::current_on(&m.id))).collect();
        // Only what can be put back exactly: a picture on every screen, no slideshow.
        if nightsky_win::wallpaper::status().0 || pictures.iter().any(|(_, p)| p.as_ref().is_none_or(|p| !std::path::Path::new(p).is_file())) {
            println!("not run: a slideshow, a solid colour or a missing picture could not be put back as it was");
            return None;
        }
        // Windows can name its own working copy as the picture. A change
        // rewrites that file, so "putting it back" would keep the test
        // picture (it did, once, on 2026-12-11).
        if pictures.iter().any(|(_, p)| p.as_deref().is_some_and(|p| std::path::Path::new(p).file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("transcodedwallpaper")))) {
            println!("not run: Windows names its own working copy as the picture, which this test would overwrite");
            return None;
        }
        Some(Self { monitors, pictures, position: nightsky_win::wallpaper::position(), colour: nightsky_win::wallpaper::background(), history: nightsky_win::wallpaper::history(), drawn: nightsky_win::wallpaper::transcoded(), items: items_playing() })
    }

    /// The items that don't play any more are opened again; whether all do.
    fn items_back(&self) -> bool {
        use crate::wallpaper::engine;
        for _ in 0..3 {
            let now = items_playing();
            let gone: Vec<_> = self.items.iter().filter(|i| !now.contains(i)).collect();
            if gone.is_empty() {
                return true;
            }
            let Some(install) = engine::Install::find() else { return false };
            for (location, project) in gone {
                let _ = engine::send(&install, &engine::Control::Open { project: project.clone(), location: location.clone() });
            }
            std::thread::sleep(Duration::from_millis(2500));
        }
        false
    }

    /// The picture on the first screen.
    pub(crate) fn picture(&self) -> Option<String> {
        self.pictures.first().and_then(|(_, p)| p.clone())
    }

    /// Pictures, fit, colour, then the history last; whether the
    /// pictures and the history are back. The pictures are set again
    /// until Windows' own copies are the sizes they were.
    pub(crate) fn restore(&self) -> (bool, bool) {
        let sizes = |t: &nightsky_win::wallpaper::Transcoded| t.0.iter().map(|(n, len, _)| (n.clone(), *len)).collect::<Vec<_>>();
        let one = self.pictures.first().and_then(|(_, p)| p.clone()).filter(|p| self.pictures.iter().all(|(_, q)| q.as_deref() == Some(p.as_str())));
        for attempt in 0..3 {
            match &one {
                // The same picture everywhere goes back set for every
                // screen at once, which also drops the per-screen copies
                // (`Transcoded_000`…) a per-screen change leaves.
                Some(p) => {
                    let _ = nightsky_win::wallpaper::set(p);
                }
                None => {
                    for (id, path) in &self.pictures {
                        if let Some(p) = path {
                            let _ = nightsky_win::wallpaper::set_on(id, p);
                        }
                    }
                }
            }
            let until = Instant::now() + Duration::from_secs(4);
            while Instant::now() < until && sizes(&nightsky_win::wallpaper::transcoded()) != sizes(&self.drawn) {
                std::thread::sleep(Duration::from_millis(100));
            }
            if sizes(&nightsky_win::wallpaper::transcoded()) == sizes(&self.drawn) {
                break;
            }
            println!("restore {attempt}: Windows' copy isn't the user's picture yet; setting it again");
        }
        if let Some(p) = self.position {
            nightsky_win::wallpaper::set_position(p);
        }
        if let Some(c) = self.colour {
            nightsky_win::wallpaper::set_background(c);
        }
        std::thread::sleep(Duration::from_millis(800));
        nightsky_win::wallpaper::set_history(&self.history);
        let back = self.items_back() && self.pictures.iter().all(|(id, p)| nightsky_win::wallpaper::current_on(id) == *p) && sizes(&nightsky_win::wallpaper::transcoded()) == sizes(&self.drawn);
        (back, nightsky_win::wallpaper::history() == self.history)
    }
}

/// A picture of my own: a top-to-bottom gradient, as a PNG in `dir`.
pub(crate) fn gradient(dir: &std::path::Path, name: &str, (w, h): (u32, u32), a: [u8; 3], b: [u8; 3]) -> String {
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let t = y as f32 / h as f32;
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            for c in 0..3 {
                px[i + c] = (f32::from(a[c]) * (1.0 - t) + f32::from(b[c]) * t) as u8;
            }
            px[i + 3] = 255;
        }
    }
    let file = dir.join(name);
    nightsky_win::image::save_png(&file, &px, w, h).unwrap();
    file.display().to_string()
}

/// The first quick changes in a fresh process (as after nightskyd starts),
/// each step's time printed: which hand-off signal the first one waits
/// on. Run from a shell with the real AppData (`transcoded` reads it). Hold the screen lock and set `NIGHTSKY_WALL_LIVE=1`.
#[test]
#[ignore = "live: changes the real wallpaper for a few seconds, then puts it back"]
fn live_first_quick_changes() {
    if std::env::var_os("NIGHTSKY_WALL_LIVE").is_none() {
        return;
    }
    // SAFETY: COM for the wallpaper object on this test thread.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let Some(saved) = Saved::take() else { return };
    let dir = std::env::temp_dir().join(format!("nightsky-wall-first-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let size = (saved.monitors[0].rect.2.max(1) as u32, saved.monitors[0].rect.3.max(1) as u32);
    let pictures = [gradient(&dir, "a.png", size, [160, 60, 20], [40, 10, 60]), gradient(&dir, "b.png", size, [30, 120, 160], [10, 40, 20]), gradient(&dir, "c.png", size, [90, 90, 30], [20, 20, 70])];
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    println!("AppData redirected: {}", appdata.to_lowercase().contains("packages"));
    let settings = nightsky_engine::WallpaperSettings { exact: "never".into(), ..Default::default() };
    let look = Look::of(&settings, &nightsky_theme::by_id("graphite"), false, true);
    let (tx, rx) = channel();
    let wall = Wall::start(look, Box::new(move |s| {
        let _ = tx.send(s);
    }));
    // Pictures shown before come back from Windows' cache: the third and
    // fifth changes are of pictures already set.
    let order = [0, 1, 0, 2, 1];
    let runs = std::env::var("NIGHTSKY_WALL_RUNS").ok().and_then(|r| r.parse().ok()).unwrap_or(order.len()).min(order.len());
    let mut lines = Vec::new();
    let mut agreed = 0;
    for (k, &which) in order.iter().enumerate().take(runs) {
        let path = pictures[which].clone();
        let t = Instant::now();
        let id = wall.change(Change { path, taker: Taker::Desktop, quick: true, at: None, effect: None, screens: None });
        let until = Instant::now() + Duration::from_secs(12);
        let mut landed = false;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(Says::Landed { id: i, .. }) if i == id => {
                    landed = true;
                    break;
                }
                Ok(Says::Failed { why, .. }) => {
                    lines.push(format!("change {k}: failed: {why}"));
                    break;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        let status = wall.status_json();
        if status["shell_ready"] == serde_json::Value::Bool(true) {
            agreed += 1;
        }
        lines.push(format!("change {k}: landed {landed} after {} ms; hold {}; agreed {}; steps {}", t.elapsed().as_millis(), status["hold_ms"], status["shell_ready"], status["steps"]));
        std::thread::sleep(Duration::from_millis(1500));
    }
    // What Windows says it shows, per screen and for all, before anything goes back.
    let last = pictures[order[runs.saturating_sub(1)]].clone();
    let per: Vec<String> = saved.monitors.iter().map(|m| nightsky_win::wallpaper::current_on(&m.id).map_or("none".into(), |p| if p.eq_ignore_ascii_case(&last) { "the last test picture".into() } else if saved.pictures.iter().any(|(_, q)| q.as_deref() == Some(p.as_str())) { "the user's".into() } else { "another".into() })).collect();
    let all = nightsky_win::wallpaper::current().map_or("none".into(), |p| if p.eq_ignore_ascii_case(&last) { "the last test picture".to_string() } else { "another".into() });
    lines.push(format!("before restoring: each screen names {per:?}; all screens name {all}"));
    let (back, history_back) = saved.restore();
    let _ = std::fs::remove_dir_all(&dir);
    for l in &lines {
        println!("{l}");
    }
    println!("restored {back}, history restored {history_back}");
    assert!(back && history_back, "the user's wallpaper must be back");
    assert_eq!(agreed, runs, "every change's hand-off agreed, none ended by the cap");
}

/// Wallpaper Engine both ways on the real desktop, through the real wall
/// thread: WE to WE, WE to a picture of my own, a picture to WE, for a
/// scene, a video and a web item from your library. Each change prints
/// its time, its hold, what released it and its steps; no paths. Your
/// Wallpaper Engine item and Windows' wallpaper are put back after and
/// checked. Runs only while Wallpaper Engine runs (it is never started),
/// on one screen. Hold the screen lock, set `NIGHTSKY_WALL_LIVE=1`, and
/// run it from a shell with the real AppData. `NIGHTSKY_WE_ITEMS` may name
/// the scene, video and web items (`id,id,id`). `NIGHTSKY_WALL_TRANSITION`
/// asks for one transition, and `NIGHTSKY_WE_SHORT=1` runs only out of WE
/// and into a scene and a video, each back to a picture.
/// `NIGHTSKY_WE_RUN=1` goes quickly through a video, a picture, the web
/// item and the scene, as fast presses of Win+W do. `NIGHTSKY_WE_KEEP=<folder>`
/// goes through up to eight items with a full-size still instead, and
/// keeps small frames of the desktop's own layer and each still there, to
/// see how a still and the item itself line up.
#[test]
#[ignore = "live: changes the real wallpaper and Wallpaper Engine's item for about a minute, then puts both back"]
fn live_wallpaper_engine_both_ways() {
    use crate::wallpaper::engine;
    if std::env::var_os("NIGHTSKY_WALL_LIVE").is_none() {
        return;
    }
    // SAFETY: COM for the wallpaper object on this test thread.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let Some(install) = engine::Install::find() else {
        println!("not run: Wallpaper Engine isn't installed");
        return;
    };
    if !engine::running() {
        println!("not run: Wallpaper Engine isn't running, and this never starts it");
        return;
    }
    let screens = nightsky_win::wallpaper::monitors();
    if screens.len() != 1 {
        println!("not run: one screen only");
        return;
    }
    let user = nightsky_win::process::user().map(|u| u.rsplit('\\').next().unwrap_or_default().to_string());
    let read_state = || std::fs::read_to_string(install.config()).ok().and_then(|t| engine::parse_config(&t, user.as_deref()));
    let state = read_state().expect("config.json reads");
    let location = engine::location_for(&state, &screens[0].id, 1).expect("the screen's place");
    let was = state.selected.get(&location).cloned();
    let was_item = was.as_deref().and_then(engine::item_at);
    println!("before: Wallpaper Engine shows {} on {location}", was_item.as_ref().map_or("nothing".to_string(), |i| format!("a {} item", i.kind)));
    let Some(saved) = Saved::take() else { return };
    // The scene, video and web items: named, or the first of each kind
    // (not the one shown now, so the first change is a change).
    let items = engine::Library::default().refresh(&install);
    let named: Vec<String> = std::env::var("NIGHTSKY_WE_ITEMS").map(|s| s.split(',').map(|i| i.trim().to_string()).collect()).unwrap_or_default();
    let pick = |kind: &str, n: usize| -> Option<String> {
        named.get(n).filter(|i| !i.is_empty()).cloned().or_else(|| {
            items.iter().find(|i| i.kind.eq_ignore_ascii_case(kind) && i.preview.is_some() && was_item.as_ref().is_none_or(|w| w.id != i.id)).map(|i| i.id.clone())
        })
    };
    let (scene, video, web) = (pick("scene", 0), pick("video", 1), pick("web", 2));
    println!("items: scene {} video {} web {}", scene.is_some(), video.is_some(), web.is_some());
    let dir = std::env::temp_dir().join(format!("nightsky-wall-we-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let size = (screens[0].rect.2.max(1) as u32, screens[0].rect.3.max(1) as u32);
    let still = gradient(&dir, "still.png", size, [150, 70, 30], [30, 20, 70]);
    let we = |id: &Option<String>| id.as_ref().map(|i| format!("we:{i}"));
    let short = std::env::var_os("NIGHTSKY_WE_SHORT").is_some();
    let mut order: Vec<(&str, Option<String>)> = if short { vec![("WE to a picture", Some(still.clone()))] } else { vec![("WE to WE, scene", we(&scene)), ("WE to WE, video", we(&video)), ("WE to WE, web", we(&web)), ("WE to a picture", Some(still.clone()))] };
    let into = [("a picture to WE, scene", we(&scene)), ("a picture to WE, video", we(&video)), ("a picture to WE, web", we(&web))];
    for (name, item) in into.into_iter().take(if short { 2 } else { 3 }) {
        if item.is_some() {
            order.push((name, item));
            order.push(("WE to a picture", Some(still.clone())));
        }
    }
    let run = std::env::var_os("NIGHTSKY_WE_RUN").is_some();
    if run {
        order = vec![("video", we(&video)), ("picture", Some(still.clone())), ("web", we(&web)), ("scene, resting here", we(&scene)), ("WE to a picture", Some(still.clone()))];
    }
    let keep = std::env::var_os("NIGHTSKY_WE_KEEP").map(std::path::PathBuf::from);
    if let Some(keep) = &keep {
        use crate::wallpaper::engine_still::{Source, lacks, path, pose, small};
        let _ = std::fs::create_dir_all(keep);
        let sharp = items.iter().filter(|i| named.is_empty() || named.contains(&i.id)).filter(|i| !small(&Source::of(i)) && was_item.as_ref().is_none_or(|w| w.id != i.id)).take(8);
        order = sharp
            .filter_map(|i| {
                if lacks(&Source::of(i)) {
                    println!("{}: posed again {:?}", i.id, pose(&install, i, size).map(|_| ()));
                }
                std::fs::copy(path(&Source::of(i))?, keep.join(format!("still-{}-{}.jpg", i.id, i.kind))).ok()?;
                Some(("into an item", Some(format!("we:{}", i.id))))
            })
            .collect();
    }
    // The frame strip: a second capture of the desktop layer, three
    // points (not the probes) sampled on every frame, on its own thread.
    // With the picker open over it the frames are timed, and the second
    // capture is left out (it would be timed too).
    let timing = std::env::var_os("NIGHTSKY_WALL_PICKER").is_some();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(timing));
    let epoch = Instant::now();
    let r = screens[0].rect;
    let points = [(r.0 + r.2 / 2, r.1 + r.3 / 2), (r.0 + r.2 / 3, r.1 + r.3 / 3), (r.0 + 2 * r.2 / 3, r.1 + 2 * r.3 / 3)];
    let recorder = {
        let stop = stop.clone();
        let keep = keep.clone();
        std::thread::spawn(move || {
            let mut strip: Vec<(f64, Vec<[u8; 3]>)> = Vec::new();
            let mut kept = f64::MIN;
            let Ok(gpu) = gpu::Gpu::new() else { return strip };
            let Ok(mut watch) = capture::Watch::start(&gpu) else { return strip };
            while !stop.load(Ordering::Relaxed) {
                if let Some((c, true)) = watch.colours(&gpu, &points) {
                    let at = epoch.elapsed().as_secs_f64() * 1000.0;
                    strip.push((at, c));
                    if let Some(keep) = keep.as_ref().filter(|_| at - kept >= 45.0)
                        && let Some(px) = watch.hold(&gpu, r).and_then(|p| gpu.read(&p).ok())
                    {
                        kept = at;
                        let (w, h) = (r.2 as usize / 4, r.3 as usize / 4);
                        let small: Vec<u8> = (0..w * h).flat_map(|i| {
                            let (x, y) = (i % w * 4, i / w * 4);
                            let sum = |k: usize| (0..16).map(|n| u32::from(px[((y + n / 4) * r.2 as usize + x + n % 4) * 4 + k])).sum::<u32>() / 16;
                            [sum(0) as u8, sum(1) as u8, sum(2) as u8, 255]
                        }).collect();
                        let _ = nightsky_win::wall_io::save_jpg(&keep.join(format!("f{at:07.0}.jpg")), &small, w as u32, h as u32, 0.92);
                    }
                }
                std::thread::sleep(Duration::from_millis(3));
            }
            strip
        })
    };
    let mut spans: Vec<(String, f64, f64)> = Vec::new();
    let settings = nightsky_engine::WallpaperSettings { exact: "never".into(), effect: std::env::var("NIGHTSKY_WALL_TRANSITION").unwrap_or_else(|_| "random".into()), ..Default::default() };
    let look = Look::of(&settings, &nightsky_theme::by_id("graphite"), false, true);
    let (tx, rx) = channel();
    let wall = Wall::start(look, Box::new(move |s| {
        let _ = tx.send(s);
    }));
    let mut lines = Vec::new();
    let mut landed_all = true;
    let picker = timing.then(|| pace::Picker::open(std::slice::from_ref(&still)));
    for (k, (name, path)) in order.into_iter().enumerate() {
        let Some(path) = path else { continue };
        let t = Instant::now();
        // On the clock a reader of the screen's patches logs by (ms).
        let qpc = {
            let (mut c, mut f) = (0i64, 0i64);
            // SAFETY: plain reads of the performance counter.
            unsafe {
                let _ = windows::Win32::System::Performance::QueryPerformanceCounter(&mut c);
                let _ = windows::Win32::System::Performance::QueryPerformanceFrequency(&mut f);
            }
            c as f64 * 1000.0 / f.max(1) as f64
        };
        if let Some(p) = &picker {
            p.still_open();
        }
        let _ = pace::take();
        let chosen = path.clone();
        let id = wall.change(Change { path, taker: Taker::Desktop, quick: false, at: None, effect: None, screens: None });
        if let Some(p) = &picker {
            p.chosen(id, &chosen);
        }
        if run && k < 3 {
            std::thread::sleep(Duration::from_millis(350));
            spans.push((format!("{k} {name}"), t.duration_since(epoch).as_secs_f64() * 1000.0, epoch.elapsed().as_secs_f64() * 1000.0));
            continue;
        }
        let until = Instant::now() + Duration::from_secs(15);
        let mut landed = false;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            let says = rx.recv_timeout(left);
            if let (Some(p), Ok(s)) = (&picker, &says) {
                p.heard(s);
            }
            match says {
                Ok(Says::Landed { id: i, .. }) if i == id => {
                    landed = true;
                    break;
                }
                Ok(Says::Failed { id: i, why }) if i == id => {
                    lines.push(format!("{k} {name}: failed: {why}"));
                    break;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        landed_all &= landed;
        let begun = t.duration_since(epoch).as_secs_f64() * 1000.0;
        spans.push((format!("{k} {name}"), begun, epoch.elapsed().as_secs_f64() * 1000.0 + 400.0));
        if let Some(keep) = &keep {
            let mut log = std::fs::read_to_string(keep.join("changes.txt")).unwrap_or_default();
            log += &format!("{chosen} from {begun:.0} landed {:.0}\n", epoch.elapsed().as_secs_f64() * 1000.0);
            let _ = std::fs::write(keep.join("changes.txt"), log);
        }
        let s = wall.status_json();
        lines.push(format!(
            "{k} {name}: at {qpc:.1}; landed {landed} after {} ms; transition {}; setup {} ms, played {} ms; first frame {} ms by {}; old frame held {}; engine {}; steps {}",
            t.elapsed().as_millis(),
            s["transition"],
            s["setup_ms"],
            s["played_ms"],
            s["first_frame_ms"],
            s["first_frame_by"],
            s["held"],
            s["engine"],
            s["steps"]
        ));
        if let Some(p) = &picker {
            let over = if p.stayed() { "picker open" } else { "picker closed itself" };
            lines.push(pace::line(&format!("{name}, {over}"), &pace::take()));
        } else {
            lines.push(pace::line(name, &pace::take()));
        }
        std::thread::sleep(Duration::from_millis(2500));
    }
    drop(picker);
    drop(wall);
    stop.store(true, Ordering::Relaxed);
    let strip = recorder.join().unwrap_or_default();
    // Each change's frames: how many, how many near black, the longest
    // gap between frames, and the centre's colour at ten moments.
    for (name, from, to) in &spans {
        let frames: Vec<&(f64, Vec<[u8; 3]>)> = strip.iter().filter(|(t, _)| t >= from && t <= to).collect();
        let black = frames.iter().filter(|(_, c)| c.iter().any(|p| p.iter().all(|v| *v <= 14))).count();
        let gap = frames.windows(2).map(|w| w[1].0 - w[0].0).fold(0.0, f64::max);
        let marks: Vec<String> = (0..10)
            .filter_map(|n| frames.get(n * frames.len() / 10))
            .map(|(t, c)| format!("{:.0}:{:02x}{:02x}{:02x}", t - from, c[0][0], c[0][1], c[0][2]))
            .collect();
        let gap_at = frames.windows(2).find(|w| w[1].0 - w[0].0 >= gap).map_or(0.0, |w| w[0].0 - from);
        lines.push(format!("strip {name}: {} frames, {black} near black, longest gap {gap:.0} ms at {gap_at:.0}; centre {}", frames.len(), marks.join(" ")));
    }
    // Back as it was: your item on that screen (or none), then Windows' wallpaper.
    let back_we = match was_item.as_ref() {
        Some(item) if engine::running() => engine::send(&install, &engine::Control::Open { project: item.project.clone(), location: location.clone() }).is_ok(),
        None if engine::running() => engine::send(&install, &engine::Control::Close { location: location.clone() }).is_ok(),
        _ => false,
    };
    let same = |st: &engine::State| match (&was, st.selected.get(&location)) {
        (Some(a), Some(b)) => engine::item_key(a) == engine::item_key(b),
        (None, None) => true,
        _ => false,
    };
    let until = Instant::now() + Duration::from_secs(6);
    let mut we_back = false;
    while Instant::now() < until {
        if read_state().is_some_and(|st| same(&st)) {
            we_back = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let (back, history_back) = saved.restore();
    let _ = std::fs::remove_dir_all(&dir);
    for l in &lines {
        println!("{l}");
    }
    println!("Wallpaper Engine asked back {back_we}, shows your item again {we_back}; Windows' wallpaper restored {back}, history restored {history_back}");
    assert!(we_back && back && history_back, "everything of yours must be back");
    assert!(landed_all, "every change landed");
}

/// Set by a live test: Wallpaper Engine's facts are read as usual (their
/// cost counts) but say it doesn't run, so nothing of yours is closed.
pub(crate) static NO_ENGINE: AtomicBool = AtomicBool::new(false);

/// Memory only this process uses (private bytes), in MB.
fn private_mb() -> f64 {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    // SAFETY: fills a struct of the size we pass, for our own process.
    let _ = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast::<PROCESS_MEMORY_COUNTERS>(), c.cb) };
    c.PrivateUsage as f64 / (1024.0 * 1024.0)
}

/// Memory only this process holds in RAM now (private working set, as
/// Task Manager shows it), in MB.
fn working_mb() -> f64 {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
    // SAFETY: fills a struct of the size we pass, for our own process.
    let _ = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast::<PROCESS_MEMORY_COUNTERS>(), c.cb) };
    c.PrivateWorkingSetSize as f64 / (1024.0 * 1024.0)
}

/// Processor time this process has used, in ms.
fn cpu_ms() -> f64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut a, mut b, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: fills locals for our own process.
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u) };
    let t = |f: FILETIME| ((u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)) as f64 / 10_000.0;
    t(k) + t(u)
}

/// A photo-like JPEG of my own: soft colour fields with fine grain, so it
/// decodes like a camera picture does.
pub(crate) fn photo(dir: &std::path::Path, name: &str, (w, h): (u32, u32), hue: u32) -> String {
    let mut px = vec![0u8; (w * h * 4) as usize];
    let mut seed = 0x2545_F491u32.wrapping_add(hue);
    for y in 0..h {
        for x in 0..w {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let grain = (seed % 23) as f32 - 11.0;
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let i = ((y * w + x) * 4) as usize;
            let base = [(hue & 0xFF) as f32, ((hue >> 8) & 0xFF) as f32, ((hue >> 16) & 0xFF) as f32];
            for c in 0..3 {
                let wave = ((fx * (3.0 + c as f32) + fy * 2.0).sin() * 50.0) + fy * 60.0;
                px[i + c] = (base[c] * 0.7 + wave + grain).clamp(0.0, 255.0) as u8;
            }
            px[i + 3] = 255;
        }
    }
    let file = dir.join(name);
    nightsky_win::picture::save_jpg(&file, &px, w, h, 0.9).unwrap();
    file.display().to_string()
}

/// How fast a change starts, on the real desktop: from the call to the
/// first frame on the cover (`Started`) and to landing, for a dial's next
/// and previous after a rest, the picker's Enter and any other change,
/// with each one's steps; and the process's memory at rest before and
/// after. Pictures are 4000 × 2667 JPEGs of my own; Wallpaper Engine's
/// facts are read but it is never called. Windows' wallpaper, fit, colour
/// and history are put back. Hold the screen lock, set
/// `NIGHTSKY_WALL_LIVE=1`, and run it from a shell with the real AppData.
#[test]
#[ignore = "live: changes the real wallpaper for half a minute, then puts it back"]
fn live_speed() {
    if std::env::var_os("NIGHTSKY_WALL_LIVE").is_none() {
        return;
    }
    NO_ENGINE.store(true, Ordering::Relaxed);
    // SAFETY: COM for the wallpaper object on this test thread.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let Some(saved) = Saved::take() else { return };
    let dir = std::env::temp_dir().join(format!("nightsky-wall-speed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let size = (4000, 2667);
    // A folder of four, and one more outside it (a change nothing made ready).
    let pics = [
        photo(&dir, "a.jpg", size, 0x30_60_C0),
        photo(&dir, "b.jpg", size, 0xC0_70_30),
        photo(&dir, "c.jpg", size, 0x40_B0_50),
        photo(&dir, "d.jpg", size, 0x90_30_A0),
        photo(&dir, "e.jpg", size, 0x20_A0_A0),
    ];
    // As the app does: Next and Previous of the picture asked for last, made ready.
    let around = |i: usize| if i < 4 { vec![pics[(i + 1) % 4].clone(), pics[(i + 3) % 4].clone()] } else { vec![pics[0].clone(), pics[3].clone()] };
    let rest = Duration::from_millis(std::env::var("NIGHTSKY_WALL_REST_MS").ok().and_then(|r| r.parse().ok()).unwrap_or(3000));
    let m0 = private_mb();
    let w0 = working_mb();
    let settings = nightsky_engine::WallpaperSettings { exact: "never".into(), ..Default::default() };
    let look = Look::of(&settings, &nightsky_theme::by_id("graphite"), false, true);
    let (tx, rx) = channel();
    let wall = Wall::start(look, Box::new(move |s| {
        let _ = tx.send(s);
    }));
    wall.prepare(around(0));
    std::thread::sleep(rest);
    let m1 = private_mb();
    let w1 = working_mb();
    let c1 = cpu_ms();
    std::thread::sleep(rest);
    let idle_start = cpu_ms() - c1;
    let mut lines = Vec::new();
    let mut firsts = Vec::new();
    // (label, picture, taker, quick)
    let order: [(&str, usize, Taker, bool); 6] = [
        ("dial next, first after start", 1, Taker::Desktop, true),
        ("dial next", 2, Taker::Desktop, true),
        ("dial previous", 1, Taker::Desktop, true),
        ("picker Enter", 3, Taker::Picker, false),
        ("another change (random, nothing ready)", 4, Taker::Desktop, false),
        ("dial next again", 0, Taker::Desktop, true),
    ];
    for (label, which, taker, quick) in order {
        if taker == Taker::Picker {
            // The card in focus is made ready while you look at it.
            wall.prepare(vec![pics[which].clone()]);
            std::thread::sleep(Duration::from_millis(400));
        }
        let t = Instant::now();
        let id = wall.change(Change { path: pics[which].clone(), taker, quick, at: None, effect: None, screens: None });
        wall.prepare(around(which));
        let (mut first, mut landed, mut seconds) = (None, None, 0.0);
        let until = Instant::now() + Duration::from_secs(12);
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(Says::Started { id: i, seconds: s, .. }) if i == id => {
                    first = Some(t.elapsed().as_secs_f64() * 1000.0);
                    seconds = s;
                }
                Ok(Says::Landed { id: i, .. }) if i == id => {
                    landed = Some(t.elapsed().as_secs_f64() * 1000.0);
                    break;
                }
                Ok(Says::Failed { id: i, why }) if i == id => {
                    lines.push(format!("{label}: failed: {why}"));
                    break;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        let s = wall.status_json();
        firsts.push((label, first));
        lines.push(format!("{label}: first frame {} ms, landed {} ms, transition {seconds:.2} s ({}); steps {}", first.map_or("never".into(), |f| format!("{f:.1}")), landed.map_or("never".into(), |l| format!("{l:.0}")), s["transition"], s["steps"]));
        std::thread::sleep(rest);
    }
    // At rest again a while after the last change.
    std::thread::sleep(Duration::from_secs(4));
    let m2 = private_mb();
    let w2 = working_mb();
    let c2 = cpu_ms();
    std::thread::sleep(rest);
    let idle_after = cpu_ms() - c2;
    drop(wall);
    let (back, history_back) = saved.restore();
    let _ = std::fs::remove_dir_all(&dir);
    for l in &lines {
        println!("{l}");
    }
    println!("memory (private MB): before the wall {m0:.1}, at rest after start {m1:.1}, at rest after the changes {m2:.1} (+{:.1} over before)", m2 - m0);
    println!("memory (private working set MB): before the wall {w0:.1}, at rest after start {w1:.1}, at rest after the changes {w2:.1} (+{:.1} over before)", w2 - w0);
    println!("processor at rest (whole process, {:.0} s each): after start {idle_start:.1} ms, after the changes {idle_after:.1} ms", rest.as_secs_f64());
    println!("restored {back}, history restored {history_back}");
    assert!(back && history_back, "the user's wallpaper must be back");
    assert!(firsts.iter().all(|(_, f)| f.is_some()), "every change started");
}

#[test]
fn the_transition_is_the_users_and_themes_never_choose_it() {
    let theme = nightsky_theme::by_id("washi");
    let mut s = nightsky_engine::WallpaperSettings::default();
    let look = Look::of(&s, &theme, false, true);
    assert_eq!((look.effect.as_str(), look.effect_ms, look.preset_timing, look.close_after_choosing), ("random", 0, true, true), "each its own length, not the theme's ink bleed");
    s.effect = "iris".into();
    s.effect_ms = 99_999;
    s.transition = Some("hanko".into());
    s.fit = Some("fit".into());
    s.screens = "each".into();
    let look = Look::of(&s, &theme, false, true);
    assert_eq!((look.effect.as_str(), look.effect_ms, look.fit, look.each_screen), ("iris", 10_000, Some(Fit::Fit), true), "the older key no longer drives it; the time is clamped");
    s.effect = "  ".into();
    assert_eq!(Look::of(&s, &theme, false, true).effect, "random");
}

#[test]
fn how_a_change_plays_follows_skwds_timing_and_performance_mode() {
    let look = Look { effect_ms: 900, ..Look::default() };
    let m = Moment::default();
    let h = how_for("iris", &look, &m, 1, &[], 7, (0.5, 0.5)).unwrap();
    assert_eq!((h.effect, h.seconds, h.ease), (Effect::Skwd("iris"), 0.9, None), "skwd's run linear for the set time");
    assert_eq!(h.eased(0.25), 0.25);
    let h = how_for("paper-heart", &look, &m, 1, &[], 7, (0.5, 0.5)).unwrap();
    assert_eq!(h.seconds, 3.9, "a Studio preset keeps its own length");
    let off = Look { preset_timing: false, ..look.clone() };
    assert_eq!(how_for("paper-heart", &off, &m, 1, &[], 7, (0.5, 0.5)).unwrap().seconds, 0.9);
    // Performance mode (battery saver, lighter on battery): the fade.
    let saver = Moment { battery_saver: true, lighter_on_battery: true, ..m };
    assert_eq!(how_for("sand-galaxy", &look, &saver, 1, &[], 7, (0.5, 0.5)).unwrap().effect, Effect::Skwd("fade"));
    let plugged = Moment { battery_saver: true, lighter_on_battery: false, ..m };
    assert_eq!(how_for("sand-galaxy", &look, &plugged, 1, &[], 7, (0.5, 0.5)).unwrap().effect, Effect::Skwd("sand-galaxy"));
    // Reduced motion still plays; Project Night Sky's own keep their ease.
    let calm = Moment { calm: true, animations: false, ..m };
    let h = how_for("nightsky:iris", &look, &calm, 1, &[], 7, (0.5, 0.5)).unwrap();
    assert!(matches!(h.effect, Effect::NightSky(_)) && h.ease.is_some() && h.seconds > 0.2, "{h:?}");
    assert_eq!(how_for("nightsky:iris", &off, &calm, 1, &[], 7, (0.5, 0.5)).unwrap().seconds, 0.9, "preset timing off: the set time");
    // Random picks one of skwd's.
    let h = how_for("random", &look, &m, 123_456_789, &[], 7, (0.5, 0.5)).unwrap();
    assert!(matches!(h.effect, Effect::Skwd(_)));
}

#[test]
fn uniforms_place_each_picture_on_its_screen() {
    let screen = Rect::new(0.0, 0.0, 2560.0, 1600.0);
    let from = fit::place(Fit::Fit, (1920, 1080), screen, &[screen]);
    let u = uniforms((2560, 1600), 0.25, Some(&from), None, 0x102030, 0x102030, &Look::default(), 0.5, 1.0, (0.5, 0.5), 1.0);
    assert_eq!(u.head[0], 0.25);
    assert_eq!(u.own[..2], [1.0, 0.0], "only the old picture is ours");
    assert!((u.from_place[1] - 0.05).abs() < 1e-6);
    assert!((u.from_fill[0] - 16.0 / 255.0).abs() < 1e-6);
}

