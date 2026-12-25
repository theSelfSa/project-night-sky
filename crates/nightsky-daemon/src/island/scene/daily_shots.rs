//! Keep awake's mark and a sign-in code, drawn off screen to pictures in
//! NIGHTSKY_SHOTS for a look. Made-up data only; nothing touches the screen.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use crate::island::gfx::{Offscreen, in_our_fonts};
use crate::island::{ActivityView, Clock, Phase, Show};

/// Pictures over a plain ground, one under another.
struct Sheet {
    width: u32,
    rows: Vec<u8>,
    ground: [u8; 3],
}

impl Sheet {
    /// Adds the top `keep` rows of a picture with its alpha (BGRA, premultiplied).
    fn add(&mut self, pixels: &[u8], keep: u32) {
        for px in pixels[..(self.width * keep * 4) as usize].chunks_exact(4) {
            let left = 255 - u32::from(px[3]);
            self.rows.extend((0..3).map(|c| (u32::from(px[c]) + u32::from(self.ground[c]) * left / 255).min(255) as u8).chain([255]));
        }
    }

    fn save(&self, path: &std::path::Path) {
        nightsky_win::image::save_png(path, &self.rows, self.width, self.rows.len() as u32 / self.width / 4).unwrap();
    }
}

fn code(phase: Phase) -> ActivityView {
    let done = phase == Phase::Done;
    ActivityView {
        id: crate::island::SECRET.into(),
        icon: "lock".into(),
        art: None,
        title: if done { "Code copied" } else { "Sign-in code" }.into(),
        detail: if done { "Leaves the clipboard in a minute" } else { "Messages" }.into(),
        progress: None,
        value: if done { "Copied" } else { "482910" }.into(),
        clock: None,
        phase,
        actions: if done { vec![] } else { vec![("Copy".into(), "copy".into()), ("Hide".into(), "close".into())] },
        on_island: true,
    }
}

fn awake() -> ActivityView {
    ActivityView {
        id: "awake:on".into(),
        icon: "awake".into(),
        title: "Keep awake".into(),
        detail: "Until 23:40".into(),
        value: "On".into(),
        phase: Phase::Running,
        actions: vec![("+1 hour".into(), "add".into()), ("Stop".into(), "stop".into())],
        on_island: false,
        ..code(Phase::Running)
    }
}

#[test]
#[ignore = "draws to pictures for a look (needs NIGHTSKY_SHOTS)"]
fn draws_keep_awake_and_codes_for_a_look() {
    let Ok(dir) = std::env::var("NIGHTSKY_SHOTS") else { return };
    // SAFETY: COM for this test thread, for writing the pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let now = Instant::now();
    let download = ActivityView { id: "dl:1".into(), icon: "download".into(), title: "report.pdf".into(), detail: "Zen".into(), progress: Some(0.4), value: "40%".into(), clock: Some(Clock::Since(now)), actions: vec![], ..code(Phase::Running) };
    let on = |words: &str| Show::Awake(Some(words.into()));
    let all = Show::Activities;
    let states: Vec<(Vec<Show>, u8)> = vec![
        (vec![on("until 23:40")], 0),
        (vec![on("On")], 0),
        (vec![on("with Blender")], 0),
        (vec![on("until 23:40"), all(vec![download, awake()])], 0),
        (vec![on("until 23:40"), Show::Chip { icon: "awake".into(), label: "Staying awake · until 23:40".into(), tone: crate::island::Tone::Good }], 0),
        (vec![Show::Notice { icon: "battery".into(), title: "Keep awake ended".into(), text: "Battery at 20%, the PC may sleep".into() }], 0),
        (vec![all(vec![code(Phase::Running)])], 0),
        (vec![all(vec![code(Phase::Running)])], 1),
        (vec![all(vec![code(Phase::Running), awake()])], 2),
        (vec![all(vec![code(Phase::Running)]), all(vec![code(Phase::Done)])], 0),
    ];
    for (id, mode, ground) in [("graphite", nightsky_theme::Mode::Dark, [92, 84, 70]), ("washi", nightsky_theme::Mode::Light, [205, 214, 220]), ("bridge", nightsky_theme::Mode::Dark, [92, 84, 70])] {
        let theme = Arc::new(in_our_fonts(nightsky_theme::resolve_for(id, &[], mode).0));
        for scale in [1.0f32, 2.0] {
            let (w, h) = ((CANVAS_W * scale) as u32, (CANVAS_H * scale) as u32);
            let mut stage = Offscreen::new(w, h, scale).unwrap();
            stage.set_theme(theme.clone());
            let mut sheet = Sheet { width: w, rows: Vec::new(), ground };
            for (shows, how) in &states {
                let mut s = Scene::new();
                s.set_form(&theme);
                s.appear();
                for show in shows {
                    s.apply(show.clone(), now);
                }
                match how {
                    1 => s.set_expanded(true),
                    2 => _ = s.open_dashboard(),
                    _ => {}
                }
                for i in 0..240u64 {
                    s.step(1.0 / 120.0, now + Duration::from_micros(i * 8333));
                }
                let pixels = stage.render(|g| s.draw(g, now + Duration::from_secs(1))).unwrap();
                sheet.add(&pixels, if *how == 0 { (52.0 * scale) as u32 } else { h });
            }
            sheet.save(&dir.join(format!("island-{id}-{}.png", (scale * 100.0) as u32)));
        }
        // The mark comes up by itself, then beside a download: every 24 ms.
        let (w, h) = (CANVAS_W as u32, CANVAS_H as u32);
        let mut stage = Offscreen::new(w, h, 1.0).unwrap();
        stage.set_theme(theme.clone());
        let mut sheet = Sheet { width: w, rows: Vec::new(), ground };
        let mut s = Scene::new();
        s.set_form(&theme);
        s.appear();
        s.apply(on("until 23:40"), now);
        for frame in 0..60u64 {
            if frame == 30 {
                s.apply(all(vec![code(Phase::Running)]), now);
            }
            let at = now + Duration::from_micros(frame * 8333);
            if frame % 3 == 0 {
                let pixels = stage.render(|g| s.draw(g, at)).unwrap();
                sheet.add(&pixels, 40);
            }
            s.step(1.0 / 120.0, at);
        }
        sheet.save(&dir.join(format!("island-{id}-motion.png")));
    }
}
