//! States drawn off screen, to pictures in NIGHTSKY_SHOTS for a look: the
//! brightness bar, Num Lock, a lyric line, now playing with the spectrum, the
//! media pane, the shelf, the monitor, and where the island stands. Made-up
//! data only; nothing reads or touches the screen.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use crate::island::gfx::in_our_fonts;

/// Settles a scene and draws it to a picture, at `scale`.
fn picture(scene: &mut Scene, theme: &Arc<Theme>, scale: f32, now: Instant) -> (Vec<u8>, u32, u32) {
    let (w, h) = ((CANVAS_W * scale) as u32, (CANVAS_H * scale) as u32);
    let mut stage = crate::island::gfx::Offscreen::new(w, h, scale).unwrap();
    stage.set_theme(theme.clone());
    for i in 0..240u64 {
        scene.step(1.0 / 120.0, now + Duration::from_micros(i * 8333));
    }
    let pixels = stage.render(|g| scene.draw(g, now + Duration::from_secs(2))).unwrap();
    (pixels, w, h)
}

fn fresh(theme: &Arc<Theme>) -> Scene {
    let mut scene = Scene::new();
    scene.set_form(theme);
    scene.appear();
    scene
}

fn playing(title: &str, artist: &str) -> crate::island::NowPlaying {
    crate::island::NowPlaying { title: title.into(), artist: artist.into(), app: "Made-up Player".into(), playing: true, position: Some(44.6), duration: Some(215.0), art: None }
}

/// A made-up spectrum: low and middle bands up, the top quiet.
fn levels() -> [f32; crate::island::spectrum::BANDS] {
    let mut l = [0.0; crate::island::spectrum::BANDS];
    for (i, v) in l.iter_mut().enumerate() {
        *v = (0.95 - i as f32 * 0.04).max(0.1) * if i % 3 == 1 { 0.6 } else { 1.0 };
    }
    l
}

#[test]
#[ignore = "draws Phase G's states to pictures for a look (needs NIGHTSKY_SHOTS)"]
fn draws_phase_g_for_a_look() {
    let Ok(dir) = std::env::var("NIGHTSKY_SHOTS") else { return };
    // SAFETY: COM for this test thread, for writing the pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let dir = std::path::PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);
    let theme = Arc::new(in_our_fonts(nightsky_theme::resolve_for("ghost", &[], nightsky_theme::Mode::Dark).0));
    let now = Instant::now();
    let save = |name: &str, (pixels, w, h): (Vec<u8>, u32, u32)| nightsky_win::image::save_png(&dir.join(name), &pixels, w, h).unwrap();

    // G1: the brightness keys' bar, and Num Lock beside Caps Lock.
    let mut s = fresh(&theme);
    s.apply(Show::Level { icon: "brightness".into(), label: "Brightness".into(), level: 0.64 }, now);
    save("g1-brightness.png", picture(&mut s, &theme, 1.0, now));
    let mut s = fresh(&theme);
    s.apply(Show::Chip { icon: "keyboard".into(), label: "Num Lock on".into(), tone: crate::island::Tone::Warm }, now);
    save("g1-num-lock.png", picture(&mut s, &theme, 1.0, now));

    // G2: a lyric line (made-up words), on the island and in now playing.
    let lines = crate::lyrics::parse_lrc("[00:40.00]First made-up line\n[00:44.50]A line sung right now, made up\n[00:50.00]The next made-up line");
    let lyrics = Arc::new(crate::lyrics::Lyrics { artist: "Made-up Band".into(), title: "Made-up Song".into(), found: crate::lyrics::Found::Synced, lines });
    let mut s = fresh(&theme);
    s.apply(Show::Media(Some(playing("Made-up Song", "Made-up Band"))), now);
    s.apply(Show::Lyrics(Some(lyrics.clone())), now);
    s.tick(now);
    save("g2-lyric-line.png", picture(&mut s, &theme, 1.0, now));
    let mut s = fresh(&theme);
    s.apply(Show::Media(Some(playing("Made-up Song", "Made-up Band"))), now);
    s.apply(Show::Lyrics(Some(lyrics)), now);
    s.tick(now);
    s.open_dashboard();
    save("g2-media-pane-lyric.png", picture(&mut s, &theme, 1.0, now));

    // G3: now playing with the spectrum in place of pause, small and open.
    let mut s = fresh(&theme);
    s.apply(Show::NowPlaying(playing("Made-up Song", "Made-up Band")), now);
    s.set_spectrum(Some(levels()));
    save("g3-spectrum-small.png", picture(&mut s, &theme, 1.0, now));
    s.set_expanded(true);
    s.set_spectrum(Some(levels()));
    save("g3-spectrum-open.png", picture(&mut s, &theme, 1.0, now));
    let mut s = fresh(&theme);
    s.apply(Show::Media(Some(playing("Made-up Song", "Made-up Band"))), now);
    s.open_dashboard();
    s.set_spectrum(Some(levels()));
    save("g3-spectrum-media-pane.png", picture(&mut s, &theme, 1.0, now));

    // G4: files dragged over the island, just dropped, and the shelf's pane.
    let held: Vec<String> = ["C:/Made/Up/Reports/q3-summary.pdf", "C:/Made/Up/Pictures/beach.jpg", "D:/Made/Up/notes.txt", "C:/Made/Up/Code/plan.md"].iter().map(|s| s.to_string()).collect();
    let mut s = fresh(&theme);
    s.set_shelf(held[..1].to_vec());
    s.set_shelf_over(true);
    save("g4-shelf-drag-over.png", picture(&mut s, &theme, 1.0, now));
    let mut s = fresh(&theme);
    s.set_shelf(held.clone());
    s.shelf_dropped(now);
    save("g4-shelf-dropped.png", picture(&mut s, &theme, 1.0, now));
    for (name, files) in [("g4-shelf-pane-3.png", held[..3].to_vec()), ("g4-shelf-pane-4.png", held.clone())] {
        let mut s = fresh(&theme);
        s.set_shelf(files);
        s.shelf_dropped(now);
        s.open_dashboard();
        save(name, picture(&mut s, &theme, 1.0, now));
    }

    // G6: the hardware monitor, with every reading and with one missing.
    let mut s = fresh(&theme);
    s.set_monitor(true);
    s.set_load(Some(nightsky_win::stats::Load { cpu: 23.0, memory: 61.0, gpu: Some(12.0), disk: Some(7.0), down: 2_400_000.0, up: 120_000.0 }));
    save("g6-monitor.png", picture(&mut s, &theme, 1.0, now));
    let mut s = fresh(&theme);
    s.set_monitor(true);
    s.set_load(Some(nightsky_win::stats::Load { cpu: 96.0, memory: 88.0, gpu: None, disk: Some(100.0), down: 12_000_000.0, up: 3_000.0 }));
    save("g6-monitor-busy.png", picture(&mut s, &theme, 1.0, now));
    let mut s = fresh(&theme);
    s.open_dashboard();
    s.scroll(9);
    s.set_load(Some(nightsky_win::stats::Load { cpu: 23.0, memory: 61.0, gpu: Some(12.0), disk: Some(7.0), down: 2_400_000.0, up: 120_000.0 }));
    save("g6-system-pane-disk.png", picture(&mut s, &theme, 1.0, now));

    // G7: where the island stands on a made-up 1920-pixel screen, and at 150%.
    for (name, at, shift) in [("g7-top-centre.png", nightsky_engine::Along::Part, 0), ("g7-left.png", nightsky_engine::Along::Left, 0), ("g7-right.png", nightsky_engine::Along::Right, 0), ("g7-centre-shift-200.png", nightsky_engine::Along::Centre, 200)] {
        let mut s = fresh(&theme);
        s.set_monitor(true);
        s.set_load(Some(nightsky_win::stats::Load { cpu: 23.0, memory: 61.0, gpu: Some(12.0), disk: Some(7.0), down: 2_400_000.0, up: 120_000.0 }));
        let (pixels, w, h) = picture(&mut s, &theme, 1.0, now);
        let centre = crate::island::place::island_centre(0, 1920, 1.0, at, shift);
        save(name, on_a_screen(&pixels, w, h, 1920, centre));
    }
    let mut s = fresh(&theme);
    s.set_monitor(true);
    s.set_load(Some(nightsky_win::stats::Load { cpu: 23.0, memory: 61.0, gpu: Some(12.0), disk: Some(7.0), down: 2_400_000.0, up: 120_000.0 }));
    save("g7-size-150.png", picture(&mut s, &theme, 1.5, now));
}

/// The island's picture on a strip as wide as a screen, its middle at `centre`.
fn on_a_screen(pixels: &[u8], w: u32, h: u32, screen_w: u32, centre: i32) -> (Vec<u8>, u32, u32) {
    let mut out = Vec::with_capacity((screen_w * h * 4) as usize);
    for _ in 0..screen_w * h {
        out.extend_from_slice(&[58, 46, 38, 255]);
    }
    let left = centre - w as i32 / 2;
    for y in 0..h as usize {
        for x in 0..w as usize {
            let sx = left + x as i32;
            if sx < 0 || sx >= screen_w as i32 {
                continue;
            }
            let from = (y * w as usize + x) * 4;
            let to = (y * screen_w as usize + sx as usize) * 4;
            let a = pixels[from + 3] as u32;
            for c in 0..3 {
                // Premultiplied: what's drawn, over the made-up desktop.
                out[to + c] = (pixels[from + c] as u32 + out[to + c] as u32 * (255 - a) / 255).min(255) as u8;
            }
        }
    }
    (out, screen_w, h)
}
