//! Everyday use on the real desktop: the everyday thread with the real wall
//! thread, on generated test pictures and a test video, carried the way the
//! app carries changes (a still through `wall.change`, its landing back as
//! `Landed`). The user's wallpaper, its fit, its colour and Windows' history
//! are saved first and put back after (the wall tests' `Saved`, which won't
//! run when it couldn't put them back exactly); no path is printed.
//!
//! Hold the screen lock, run from a shell with the real AppData and HKCU (the
//! Terminal panel), and set `NIGHTSKY_EVERYDAY_LIVE=1`.

use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use nightsky_engine::wall_config::{Order, Rotation, WallSet};

use super::*;
use crate::wall::machine::Taker;
use crate::wall::{Look, Says, Wall};

/// What one step did: the change asked for (its key), whether Windows shows
/// its picture after, and what was said.
struct Step {
    key: Option<String>,
    shown: bool,
    said: Vec<String>,
}

fn name(key: &Option<String>) -> String {
    key.as_deref().map(|k| std::path::Path::new(k).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| k.to_string())).unwrap_or_else(|| "-".into())
}

#[test]
#[ignore = "live: changes the real wallpaper for some seconds, then puts it back"]
fn live_rotation_back_keep_never_and_a_video_through_the_wall_thread() {
    if std::env::var_os("NIGHTSKY_EVERYDAY_LIVE").is_none() {
        return;
    }
    // SAFETY: COM for the wallpaper object on this test thread.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let Some(saved) = crate::wall::tests::Saved::take() else { return };
    let monitors = saved_monitors();
    let root = std::env::temp_dir().join(format!("nightsky-everyday-live-{}", std::process::id()));
    let pics = root.join("Test set");
    let state = root.join("state");
    std::fs::create_dir_all(&pics).unwrap();
    std::fs::create_dir_all(&state).unwrap();
    let (w, h) = (monitors[0].rect.2.max(1) as u32, monitors[0].rect.3.max(1) as u32);
    let a = crate::wall::tests::gradient(&pics, "a.png", (w, h), [160, 60, 20], [40, 10, 60]);
    let b = crate::wall::tests::gradient(&pics, "b.png", (w, h), [30, 120, 160], [10, 40, 20]);
    let c = crate::wall::tests::gradient(&pics, "c.png", (w, h), [200, 180, 40], [60, 20, 20]);
    let v = pics.join("d.mp4");
    nightsky_win::video::write_test_clip(&v, 640, 400, 30, 30).unwrap();
    let v = v.display().to_string();

    let set = WallSet { name: "Test".into(), folders: vec![pics.display().to_string()], subfolders: false, rotation: Rotation { order: Order::InOrder, ..Default::default() }, ..Default::default() };
    let settings = Settings { sets: vec![set], legacy_seconds: 0, chosen: true, folders: vec![(pics.clone(), false)], engine: false };
    let (dtx, drx) = channel::<Do>();
    let sink: Sink = Box::new(move |d| {
        let _ = dtx.send(d);
    });
    let (atx, arx) = channel::<Ask>();
    let status = Arc::new(Mutex::new(json!({})));
    let worker_status = status.clone();
    let files = Files { dir: state.clone() };
    let worker = std::thread::spawn(move || {
        // SAFETY: COM for the wallpaper object on the worker's thread.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        Worker::new(settings, None, sink, worker_status, files).run(arx);
    });
    let wall_settings = nightsky_engine::WallpaperSettings { effect: "fade".into(), exact: "never".into(), ..Default::default() };
    let look = Look::of(&wall_settings, &nightsky_theme::by_id("graphite"), false, true);
    let (wtx, wrx) = channel::<Says>();
    let wall = Wall::start(look, Box::new(move |s| {
        let _ = wtx.send(s);
    }));

    // One step: ask, then carry what comes back as the app does, until the
    // change lands (or only words come).
    let step = |ask: Ask| -> Step {
        atx.send(ask).unwrap();
        let mut out = Step { key: None, shown: false, said: Vec::new() };
        let until = Instant::now() + Duration::from_secs(15);
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match drx.recv_timeout(left.min(Duration::from_millis(1500))) {
                Ok(Do::Change(change)) => {
                    let file = change.file.clone().expect("a still to set");
                    out.key = Some(change.key.clone());
                    let id = wall.change(crate::wall::Change { path: file.clone(), taker: Taker::Desktop, quick: change.quick, at: None, effect: None, screens: change.screens.clone() });
                    if land(&wrx, id) {
                        out.shown = named_soon(&monitors, &file);
                    }
                    let shown = history::Shown { key: change.key.clone(), name: change.name.clone(), set: change.set.clone(), source: change.source.clone(), screens: change.screens.clone(), at: crate::now::unix() as i64 };
                    atx.send(Ask::Landed { shown, back: change.back }).unwrap();
                    // What the island's chip would say.
                    out.said.push(format!("chip \"{}\"", chip::label(&change.name, &change.set, &change.source)));
                    break;
                }
                Ok(Do::Said { label, .. }) => out.said.push(label),
                Ok(Do::Ahead(_)) => {}
                Ok(Do::Failed(why)) => {
                    out.said.push(format!("failed: {why}"));
                    break;
                }
                // Only words: done once they stop.
                Err(_) if !out.said.is_empty() => break,
                Err(_) => {}
            }
        }
        // Let the thread take the landing in.
        std::thread::sleep(Duration::from_millis(300));
        out
    };

    let mut report = Vec::new();
    let mut log = |what: &str, s: &Step| {
        let line = format!("{what}: {} shown={} said={:?}", name(&s.key), s.shown, s.said);
        println!("{line}");
        report.push((what.to_string(), s.key.clone(), s.shown));
    };
    let set_in_use = step(Ask::Op(Op::UseSet("Test".into())));
    log("use set", &set_in_use);
    let n1 = step(Ask::Op(Op::Next));
    log("next", &n1);
    let n2 = step(Ask::Op(Op::Next));
    log("next", &n2);
    let p1 = step(Ask::Op(Op::Previous));
    log("previous", &p1);
    let back = step(Ask::Op(Op::Back));
    log("back", &back);
    let keep = step(Ask::Op(Op::Keep));
    log("keep", &keep);
    let kept = status.lock().unwrap()["kept"].clone();
    let unkeep = step(Ask::Op(Op::Keep));
    log("keep again", &unkeep);
    let never = step(Ask::Op(Op::Never));
    log("never", &never);
    let hidden_now = Files { dir: state.clone() }.hidden().keys();
    // The video: its first frame as the still, in and then out again.
    let video = step(Ask::Op(Op::Go(v.clone())));
    log("video", &video);
    let still = video::dir().join(video::still_name(std::path::Path::new(&v)));
    let out_of_video = step(Ask::Op(Op::Next));
    log("next after the video", &out_of_video);

    drop(atx);
    let _ = worker.join();
    drop(wall);
    let (pictures_back, history_back) = saved.restore();
    println!("restored: pictures and Windows' copy {pictures_back}, history {history_back}");
    let _ = std::fs::remove_file(&still);
    let _ = std::fs::remove_dir_all(&root);

    let same = |k: &Option<String>, p: &str| k.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(p));
    // In order: the set's first, then each next; Previous undoes Next; Back
    // goes down the history.
    assert!(same(&set_in_use.key, &a) && set_in_use.shown, "the set in use starts at its first");
    assert!(set_in_use.said.iter().any(|s| s == "Wallpapers: Test"));
    assert!(same(&n1.key, &b) && n1.shown);
    assert!(same(&n2.key, &c) && n2.shown);
    assert!(same(&p1.key, &b) && p1.shown, "previous steps back in the set's order");
    assert!(same(&back.key, &c) && back.shown, "back goes to what was shown before");
    assert!(keep.key.is_none() && keep.said.iter().any(|s| s.starts_with("Kept")), "keep changes nothing");
    assert!(kept.as_str().is_some_and(|k| k.eq_ignore_ascii_case(&c)), "kept: {kept}");
    assert!(unkeep.said.iter().any(|s| s == "Rotation on again"));
    assert!(never.said.iter().any(|s| s.starts_with("Never again")) && never.shown, "never hides and moves on");
    assert!(same(&never.key, &v), "in order, on from where the hidden one stood: {:?}", never.key);
    assert!(hidden_now.contains(&library::norm(&c)), "hidden: {hidden_now:?}");
    assert!(same(&video.key, &v) && video.shown, "the video's first frame is Windows' picture");
    assert!(out_of_video.key.is_some() && out_of_video.shown, "and a picture comes in over it");
    assert!(pictures_back && history_back, "the user's wallpaper is back");
    let _ = report;
}

/// Whether Windows names `file` as every screen's wallpaper within 3 s:
/// the paper shows a change first and tells Windows after it.
fn named_soon(monitors: &[nightsky_win::wallpaper::Monitor], file: &str) -> bool {
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        if monitors.iter().all(|m| nightsky_win::wallpaper::current_on(&m.id).is_some_and(|p| p.eq_ignore_ascii_case(file))) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The screens now.
fn saved_monitors() -> Vec<nightsky_win::wallpaper::Monitor> {
    nightsky_win::wallpaper::monitors()
}

/// Waits for change `id` to land (true) or fail.
fn land(rx: &Receiver<Says>, id: u64) -> bool {
    let until = Instant::now() + Duration::from_secs(12);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(Says::Landed { id: i, .. }) if i == id => return true,
            Ok(Says::Failed { id: i, why }) if i == id => {
                println!("failed: {why}");
                return false;
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    false
}

/// The wallpaper changing on its own on the real desktop: three test
/// pictures, two of them ticked, every 30 seconds, through the real wall
/// thread. Each change comes on time, only the ticked ones show, and
/// Windows shows each. The user's wallpaper is put back after.
#[test]
#[ignore = "live: changes the real wallpaper for about two minutes, then puts it back"]
fn live_the_timer_goes_through_the_ticked_ones() {
    if std::env::var_os("NIGHTSKY_EVERYDAY_LIVE").is_none() {
        return;
    }
    // SAFETY: COM for the wallpaper object on this test thread.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let Some(saved) = crate::wall::tests::Saved::take() else { return };
    let monitors = saved_monitors();
    let root = std::env::temp_dir().join(format!("nightsky-everyday-timer-{}", std::process::id()));
    let pics = root.join("pics");
    let state = root.join("state");
    std::fs::create_dir_all(&pics).unwrap();
    std::fs::create_dir_all(&state).unwrap();
    let (w, h) = (monitors[0].rect.2.max(1) as u32, monitors[0].rect.3.max(1) as u32);
    let a = crate::wall::tests::gradient(&pics, "a.png", (w, h), [160, 60, 20], [40, 10, 60]);
    let b = crate::wall::tests::gradient(&pics, "b.png", (w, h), [30, 120, 160], [10, 40, 20]);
    let c = crate::wall::tests::gradient(&pics, "c.png", (w, h), [200, 180, 40], [60, 20, 20]);

    let settings = Settings { sets: vec![], legacy_seconds: 30, chosen: true, folders: vec![(pics.clone(), false)], engine: false };
    let (dtx, drx) = channel::<Do>();
    let sink: Sink = Box::new(move |d| {
        let _ = dtx.send(d);
    });
    let (atx, arx) = channel::<Ask>();
    let files = Files { dir: state.clone() };
    let worker = std::thread::spawn(move || {
        // SAFETY: COM for the wallpaper object on the worker's thread.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        Worker::new(settings, None, sink, Arc::default(), files).run(arx);
    });
    let wall_settings = nightsky_engine::WallpaperSettings { effect: "fade".into(), exact: "never".into(), ..Default::default() };
    let look = Look::of(&wall_settings, &nightsky_theme::by_id("graphite"), false, true);
    let (wtx, wrx) = channel::<Says>();
    let wall = Wall::start(look, Box::new(move |s| {
        let _ = wtx.send(s);
    }));
    for k in [&a, &c] {
        atx.send(Ask::Pick { set: TICKED.into(), key: k.clone(), add: true }).unwrap();
    }

    // Carry three changes as the app does, noting when each was asked for.
    let started = Instant::now();
    let mut changes: Vec<(f32, String, bool)> = Vec::new();
    let mut said = Vec::new();
    let until = started + Duration::from_secs(150);
    while changes.len() < 3 {
        let Some(left) = until.checked_duration_since(Instant::now()) else { break };
        match drx.recv_timeout(left) {
            Ok(Do::Change(change)) => {
                let at = started.elapsed().as_secs_f32();
                let file = change.file.clone().expect("a still to set");
                let id = wall.change(crate::wall::Change { path: file.clone(), taker: Taker::Desktop, quick: change.quick, at: None, effect: None, screens: change.screens.clone() });
                let landed = land(&wrx, id);
                let named = landed && named_soon(&monitors, &file);
                let shown = landed && named;
                println!("{at:.1} s: {} landed={landed} Windows names it={named}", name(&Some(change.key.clone())));
                let shown_now = history::Shown { key: change.key.clone(), name: change.name.clone(), set: change.set.clone(), source: change.source.clone(), screens: change.screens.clone(), at: crate::now::unix() as i64 };
                atx.send(Ask::Landed { shown: shown_now, back: change.back }).unwrap();
                changes.push((at, change.key, shown));
            }
            Ok(Do::Said { label, .. }) => said.push(label),
            Ok(Do::Failed(why)) => said.push(format!("failed: {why}")),
            Ok(_) => {}
            Err(_) => break,
        }
    }

    drop(atx);
    let _ = worker.join();
    drop(wall);
    let (pictures_back, history_back) = saved.restore();
    println!("restored: pictures and Windows' copy {pictures_back}, history {history_back}; said {said:?}");
    let _ = std::fs::remove_dir_all(&root);

    assert_eq!(changes.len(), 3, "three changes in 150 s: {changes:?} {said:?}");
    let ticked = |k: &str| k.eq_ignore_ascii_case(&a) || k.eq_ignore_ascii_case(&c);
    assert!(changes.iter().all(|(_, k, shown)| ticked(k) && *shown), "only the ticked, each shown: {changes:?}");
    assert!(!changes.iter().any(|(_, k, _)| k.eq_ignore_ascii_case(&b)));
    // The first after the first look (5 s) and its 30 s wait; then every 30 s
    // (a change landing restarts the wait), each within a couple of seconds.
    for pair in changes.windows(2) {
        let gap = pair[1].0 - pair[0].0;
        assert!((29.0..=34.0).contains(&gap), "every 30 s: {changes:?}");
    }
    assert!((33.0..=40.0).contains(&changes[0].0), "the first: {changes:?}");
    assert!(pictures_back && history_back, "the user's wallpaper is back");
}
