//! Pictures made without a window: theme thumbnails and design previews.

use std::sync::Arc;
use std::time::{Duration, Instant};

use nightsky_engine::WheelView;

use super::nav::Nav;
use super::{CANVAS_H, CANVAS_W, Show, dock, gfx, panel, scene};

/// One picture per theme, of the real wheel, for the theme browser. Pictures
/// are named by what they show, so only a changed theme is drawn again, and
/// `index.json` says which is whose.
pub fn thumbnails(dir: &std::path::Path, themes: &[nightsky_theme::Theme], wheel: WheelView, status: Show) -> windows::core::Result<()> {
    const SCREEN: (u32, u32) = (2560, 1600);
    // The middle of the screen, then halved: sharper than drawing small.
    const CUT: (u32, u32) = (1040, 800);
    let _ = std::fs::create_dir_all(dir);
    let mut stage = None;
    let mut index = serde_json::Map::new();
    for theme in themes {
        let file = format!("{:016x}.png", super::kit::fingerprint(theme));
        index.insert(theme.id.clone(), file.clone().into());
        let path = dir.join(&file);
        if path.exists() {
            continue;
        }
        let stage = match &mut stage {
            Some(s) => s,
            None => stage.insert(gfx::Offscreen::new(SCREEN.0, SCREEN.1, 1.5)?),
        };
        stage.set_theme(Arc::new(theme.clone()));
        let mut scene = scene::Scene::new();
        let now = Instant::now();
        scene.apply(status.clone(), now);
        scene.apply(Show::Wheel(wheel.clone()), now);
        scene.appear();
        for i in 0..240u64 {
            scene.step(1.0 / 120.0, now + Duration::from_micros(i * 1_000_000 / 120));
        }
        let pixels = stage.render(|g| scene.draw_wheel(g, now + Duration::from_secs(2), 1.5, (0, 0)))?;
        let (w, h) = (CUT.0 / 2, CUT.1 / 2);
        let mut small = Vec::with_capacity((w * h * 4) as usize);
        let (left, top) = ((SCREEN.0 - CUT.0) / 2, (SCREEN.1 - CUT.1) / 2);
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0u32; 3];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let at = (((top + y * 2 + dy) * SCREEN.0 + left + x * 2 + dx) * 4) as usize;
                    let alpha = pixels[at + 3] as u32;
                    // Over a dim evening picture, so see-through themes show as such.
                    let under = [60 + y * 50 / h, 40 + x * 30 / w, 34];
                    for c in 0..3 {
                        sum[c] += pixels[at + c] as u32 + under[c] * (255 - alpha) / 255;
                    }
                }
                small.extend_from_slice(&[(sum[0] / 4) as u8, (sum[1] / 4) as u8, (sum[2] / 4) as u8, 255]);
            }
        }
        nightsky_win::image::save_png(&path, &small, w, h)?;
    }
    // Pictures of themes that have since changed.
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.ends_with(".png") && !index.values().any(|f| f.as_str() == Some(name.as_str())) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let text = serde_json::Value::Object(index).to_string();
    std::fs::write(dir.join("index.json"), text).map_err(|e| windows::core::Error::new(windows::core::HRESULT(-1), e.to_string()))
}

/// Renders sample scenes to BMP files without a window (design checks).
pub fn preview(dir: &std::path::Path, samples: &[(&str, Vec<Show>)]) -> windows::core::Result<()> {
    let scale = 1.5;
    let (w, h) = ((CANVAS_W * scale) as u32, (CANVAS_H * scale) as u32);
    let mut offscreen = gfx::Offscreen::new(w, h, scale)?;
    // The wheel covers the whole screen; previews draw it on a 2560 x 1600 one.
    let (screen_w, screen_h) = (2560, 1600);
    let mut stage = gfx::Offscreen::for_motion(screen_w, screen_h, scale)?;
    let mut sofa = [gfx::Offscreen::new((CANVAS_W * 2.25) as u32, (CANVAS_H * 2.25) as u32, 2.25)?, gfx::Offscreen::new((CANVAS_W * 3.0) as u32, (CANVAS_H * 3.0) as u32, 3.0)?];
    let mut sofa_stage = [gfx::Offscreen::for_motion(screen_w, screen_h, 2.25)?, gfx::Offscreen::for_motion(screen_w, screen_h, 3.0)?];
    for (name, shows) in samples {
        let mut scene = scene::Scene::new();
        // "sofa-150.notice": that sample at that size.
        let big = ["sofa-150.", "sofa-200."].iter().position(|p| name.starts_with(p));
        let (offscreen, stage, scale, w, h) = match big {
            Some(k) => {
                scene.set_ui(if k == 0 { 1.5 } else { 2.0 });
                let s = sofa_stage[k].scale();
                (&mut sofa[k], &mut sofa_stage[k], s, (CANVAS_W * s) as u32, (CANVAS_H * s) as u32)
            }
            None => (&mut offscreen, &mut stage, scale, w, h),
        };
        // "theme-sumi", "theme-sumi.games": that colour suit.
        let id = name.strip_prefix("theme-").map_or("ghost", |rest| rest.split_once('.').map_or(rest, |(id, _)| id));
        let light = std::env::var("NIGHTSKY_PREVIEW_MODE").is_ok_and(|m| m == "light");
        let mode = if light { nightsky_theme::Mode::Light } else { nightsky_theme::Mode::Dark };
        let theme = Arc::new(nightsky_theme::resolve_for(id, &[], mode).0);
        stage.set_theme(theme.clone());
        scene.set_form(&theme);
        offscreen.set_theme(theme);
        let now = Instant::now();
        for s in shows.clone() {
            scene.apply(s, now);
        }
        if let Some(pane) = name.strip_prefix("dashboard") {
            scene.open_dashboard();
            // "dashboard-2": two panes down from where it opens.
            scene.scroll(pane.trim_start_matches('-').parse().unwrap_or(0));
            scene.set_load(Some(nightsky_win::stats::Load { cpu: 23.0, memory: 61.0, gpu: Some(92.0), disk: Some(7.0), down: 2_400_000.0, up: 120_000.0 }));
        }
        // "activities-swapped": after a click on the bubble.
        if name.contains("swapped") {
            scene.swap();
        }
        scene.appear();
        if std::env::var_os("NIGHTSKY_PREVIEW_FULL").is_some() {
            scene.set_expanded(true);
        }
        // "wheel-open@200": that many ms into the animation; else once it has settled.
        let ms: u64 = name.split_once('@').and_then(|(_, ms)| ms.parse().ok()).unwrap_or(2500);
        let frames = ms * 120 / 1000;
        for i in 0..frames {
            scene.step(1.0 / 120.0, now + Duration::from_micros(i * 1_000_000 / 120));
        }
        let at = now + Duration::from_millis(ms);
        // A wheel has its own window: render that instead of the island.
        // Pictures come in over a moment: past that for the frames that are looked at.
        let _ = stage.render(|g| if scene.wheel_wanted() || !scene.wheel_gone() { scene.draw_wheel(g, at, scale, (0, 0)) } else { g.begin() });
        let _ = offscreen.render(|g| scene.draw(g, at));
        std::thread::sleep(Duration::from_millis(super::motion::PICTURE_MS as u64 + 10));
        let (pixels, w, h) = if scene.wheel_wanted() || !scene.wheel_gone() {
            // The first frame also makes its bitmaps; the last shows the running cost.
            let mut best = f64::MAX;
            let mut pixels = Vec::new();
            for _ in 0..4 {
                let started = Instant::now();
                pixels = stage.render(|g| scene.draw_wheel(g, at, scale, (0, 0)))?;
                best = best.min(started.elapsed().as_secs_f64() * 1000.0);
            }
            println!("{name}: wheel frame drawn in {best:.1} ms");
            (pixels, screen_w, screen_h)
        } else {
            (offscreen.render(|g| scene.draw(g, at))?, w, h)
        };
        let len = pixels.len();
        let mut bmp = Vec::with_capacity(54 + len);
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&((54 + len) as u32).to_le_bytes());
        bmp.extend_from_slice(&[0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0]);
        bmp.extend_from_slice(&(w as i32).to_le_bytes());
        bmp.extend_from_slice(&(-(h as i32)).to_le_bytes());
        bmp.extend_from_slice(&[1, 0, 32, 0, 0, 0, 0, 0]);
        bmp.extend_from_slice(&(len as u32).to_le_bytes());
        bmp.extend_from_slice(&[0; 16]);
        bmp.extend_from_slice(&pixels);
        let _ = std::fs::write(dir.join(format!("{name}.bmp")), bmp);
    }
    Ok(())
}

/// Writes a frame as a PNG over a plain dark backdrop, for looking at.
fn save(dir: &std::path::Path, name: &str, pixels: &[u8], w: u32, h: u32) -> windows::core::Result<()> {
    let mut over = Vec::with_capacity(pixels.len());
    for p in pixels.chunks_exact(4) {
        let keep = 255 - u32::from(p[3]);
        over.extend_from_slice(&[(u32::from(p[0]) + 70 * keep / 255) as u8, (u32::from(p[1]) + 60 * keep / 255) as u8, (u32::from(p[2]) + 54 * keep / 255) as u8, 255]);
    }
    nightsky_win::image::save_png(&dir.join(format!("{name}.png")), &over, w, h)
}

pub(super) fn sample_apps() -> Vec<dock::DockItem> {
    let app = |name: &str, windows: usize, active: bool| dock::DockItem { key: name.to_lowercase(), name: name.into(), icon: String::new(), windows: (0..windows as isize).map(|i| (i + 1, format!("{name} window {}", i + 1))).collect(), active, pinned: true, flashing: false, progress: None, elsewhere: false };
    vec![app("Zen", 2, true), app("Terminal", 1, false), app("Venuta", 1, false), app("Files", 0, false)]
}

fn sample_desks() -> dock::Desks {
    dock::Desks { ids: vec![1, 2, 3], names: vec!["Desktop 1".into(), "Work".into(), "Games".into()], named: vec![false, true, true], apps: vec![vec![], vec![], vec![]], windows: vec![3, 2, 1], current: 1, full: true }
}

pub(super) fn sample_status() -> dock::DockStatus {
    use nightsky_win::system::{Network, Note, Paired};
    let network = |ssid: &str, quality, connected, saved, secured| Network { ssid: ssid.into(), quality, secured, connected, saved, profile: String::new(), auth: 7, cipher: 4 };
    dock::DockStatus {
        wifi_on: Some(true),
        network: Some(("Home".into(), 80)),
        networks: vec![network("Home", 80, true, true, true), network("Upstairs", 60, false, true, true), network("Cafe guest", 40, false, false, true)],
        bluetooth_on: Some(true),
        paired: vec![Paired { name: "D100H".into(), connected: true, audio: false }, Paired { name: "WH-1000XM5".into(), connected: false, audio: true }],
        volume: 0.42,
        dial: true,
        type_wheel: true,
        brightness: Some(70),
        battery: Some((76, false)),
        battery_left: Some(9000),
        outputs: vec![("a".into(), "Speakers".into(), true), ("b".into(), "LG TV".into(), false)],
        apps: vec![dock::SoundApp { exe: "zen.exe".into(), path: String::new(), name: "Zen".into(), level: 0.8, muted: false }, dock::SoundApp { exe: "vlc.exe".into(), path: String::new(), name: "VLC".into(), level: 0.35, muted: false }],
        notes: Some(vec![Note { id: 1, app: "Mail".into(), app_id: String::new(), title: "Build finished".into(), text: "Everything passed on the first go, and nothing was left to do but have a look at what it drew, then go and sit on the sofa with the dial for a while to see how it feels from there.".into(), ..Note::default() }, Note { id: 2, app: "Calendar".into(), app_id: String::new(), title: "Dentist".into(), text: "Tomorrow at ten".into(), ..Note::default() }]),
        notes_on: true,
        ..dock::DockStatus::default()
    }
}

/// One panel on the dial, drawn after each of `steps`: a frame fills in its
/// targets, as it does on screen.
#[allow(clippy::too_many_arguments)]
fn panel_sample(dir: &std::path::Path, name: &str, canvas: &mut gfx::Offscreen, kind: panel::PanelKind, anchor: f32, screen: (f32, f32), status: &dock::DockStatus, steps: &[Nav]) -> windows::core::Result<()> {
    let items = sample_apps();
    let seen = panel::Seen { status, tray: &[], item: items.first() };
    let mut panel = panel::Panel::new();
    panel.set_room(screen.1 - dock::BAR - 22.0);
    panel.open_it(kind, anchor);
    panel.nav_start();
    let settle = |panel: &mut panel::Panel| {
        for _ in 0..120 {
            panel.step(1.0 / 120.0);
        }
    };
    settle(&mut panel);
    let found = |_: &str| None;
    canvas.render(|g| panel.draw(g, &seen, screen.0, &found))?;
    for step in steps {
        match step {
            Nav::Turn(right) => drop(panel.nav_turn(*right, &seen, Instant::now())),
            Nav::Click => drop(panel.nav_click()),
            Nav::Back => drop(panel.nav_back()),
            _ => {}
        }
        canvas.render(|g| panel.draw(g, &seen, screen.0, &found))?;
    }
    settle(&mut panel);
    std::thread::sleep(Duration::from_millis(super::motion::PRESS_MS as u64 + 10));
    let pixels = canvas.render(|g| panel.draw(g, &seen, screen.0, &found))?;
    let (w, h) = panel::Panel::canvas(canvas.scale());
    // Only what has anything in it: panels sit at the bottom of a big window.
    let cut = (h as usize * 2 / 5) * (w as usize) * 4;
    save(dir, name, &pixels[cut..], w, h - h * 2 / 5)
}

/// The dock and its panels with the dial on them: the highlight, LOCK ON, and
/// each at the Sofa sizes, as PNGs.
pub fn dial_samples(dir: &std::path::Path) -> windows::core::Result<()> {
    use Nav::{Click, Turn};
    use panel::PanelKind as P;
    const SCREEN: (f32, f32) = (2560.0, 1600.0);
    let status = sample_status();
    for (theme, light) in [("graphite", false), ("sortie", false), ("bridge", false), ("mobile-suit", true), ("washi", true)] {
        let mode = if light { nightsky_theme::Mode::Light } else { nightsky_theme::Mode::Dark };
        let painted = Arc::new(nightsky_theme::resolve_for(theme, &[], mode).0);
        for (size, ui) in [("100", 1.0f32), ("150", 1.5), ("200", 2.0)] {
            let scale = 1.5 * ui;
            let (vw, vh) = (SCREEN.0 / scale, SCREEN.1 / scale);
            let tag = |what: &str| format!("dial-{theme}-{size}-{what}");
            let bar_h = ((dock::HEAD + 72.0) * scale) as u32;
            let mut bar = gfx::Offscreen::new(SCREEN.0 as u32, bar_h, scale)?;
            bar.set_theme(painted.clone());
            let mut dock = dock::Dock::new();
            dock.apply(dock::DockShow::Items(sample_apps()));
            dock.apply(dock::DockShow::Status(Box::new(status.clone())));
            dock.nav_start();
            dock.nav_turn(true, vw);
            dock.nav_turn(true, vw);
            dock.hush(false);
            for _ in 0..2 {
                for _ in 0..240 {
                    dock.step(1.0 / 120.0);
                }
                // The first frame places the name; it slides there.
                bar.render(|g| dock.draw(g, &mut |_, _| None))?;
            }
            for _ in 0..240 {
                dock.step(1.0 / 120.0);
            }
            let pixels = bar.render(|g| dock.draw(g, &mut |_, _| None))?;
            save(dir, &tag("dock"), &pixels, SCREEN.0 as u32, bar_h)?;
            if ui == 1.0 {
                // Three virtual desktops, the second in front, Files open only on another.
                let mut desks = dock::Dock::new();
                let mut apps = sample_apps();
                apps[3].elsewhere = true;
                desks.apply(dock::DockShow::Items(apps));
                desks.apply(dock::DockShow::Status(Box::new(status.clone())));
                desks.apply(dock::DockShow::Desktops(sample_desks()));
                for _ in 0..240 {
                    desks.step(1.0 / 120.0);
                }
                let pixels = bar.render(|g| desks.draw(g, &mut |_, _| None))?;
                save(dir, &tag("dock-desktops"), &pixels, SCREEN.0 as u32, bar_h)?;
            }
            let (w, h) = panel::Panel::canvas(scale);
            let mut canvas = gfx::Offscreen::new(w, h, scale)?;
            canvas.set_theme(painted.clone());
            let anchor = vw * 0.6;
            let screen = (vw, vh);
            panel_sample(dir, &tag("sound-highlight"), &mut canvas, P::Sound, anchor, screen, &status, &[Turn(true), Turn(true), Turn(true)])?;
            panel_sample(dir, &tag("sound-lock"), &mut canvas, P::Sound, anchor, screen, &status, &[Turn(true), Click, Turn(true), Turn(true), Turn(true)])?;
            if ui == 1.0 || theme == "graphite" {
                panel_sample(dir, &tag("links"), &mut canvas, P::Links, anchor, screen, &status, &[Turn(true), Turn(true), Turn(true), Click])?;
                panel_sample(dir, &tag("power"), &mut canvas, P::Power, anchor, screen, &status, &[Turn(false), Turn(false), Click])?;
                panel_sample(dir, &tag("calendar"), &mut canvas, P::Calendar, anchor, screen, &status, &[Turn(true), Click])?;
                panel_sample(dir, &tag("preview"), &mut canvas, P::Preview("zen".into()), anchor, screen, &status, &[Turn(true), Turn(true)])?;
            }
        }
    }
    Ok(())
}

/// The screens Start's previews are drawn on, as a preview's name says them:
/// (name, width and height in pixels, scale).
pub(crate) const START_SCREENS: [(&str, u32, u32, f32); 9] = [
    ("1366", 1366, 768, 1.0),
    ("1920", 1920, 1080, 1.0),
    ("1920@125", 1920, 1080, 1.25),
    ("2560", 2560, 1440, 1.0),
    ("2560@150", 2560, 1440, 1.5),
    ("2560x1600@125", 2560, 1600, 1.25),
    ("3440", 3440, 1440, 1.0),
    ("portrait", 1080, 1920, 1.0),
    ("portrait@150", 1440, 2560, 1.5),
];

/// One Start preview, named `start-<style>-<theme>-<mode>-<screen>[@<ms>]`:
/// "start-deck-graphite-dark-1920@125@200" is Flight Deck in Graphite's dark
/// look on a 1920 x 1080 screen at 125%, 200 ms into its rise.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StartShot {
    pub style: nightsky_theme::StartStyle,
    pub theme: String,
    pub light: bool,
    /// Which of [`START_SCREENS`].
    pub screen: usize,
    /// Milliseconds into the rise; none, at rest.
    pub at: Option<u32>,
}

impl StartShot {
    pub(crate) fn name(&self) -> String {
        let at = self.at.map(|ms| format!("@{ms}")).unwrap_or_default();
        format!("start-{}-{}-{}-{}{at}", self.style.id(), self.theme, if self.light { "light" } else { "dark" }, START_SCREENS[self.screen].0)
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        let name = name.strip_suffix(".png").unwrap_or(name).strip_prefix("start-")?;
        let (style, rest) = name.split_once('-')?;
        let style = nightsky_theme::StartStyle::parse(style)?;
        let mut screens: Vec<usize> = (0..START_SCREENS.len()).collect();
        // "1920@125" before "1920", so a scale isn't read as a moment.
        screens.sort_by_key(|&s| std::cmp::Reverse(START_SCREENS[s].0.len()));
        for (mode, light) in [("-dark-", false), ("-light-", true)] {
            let Some(cut) = rest.rfind(mode) else { continue };
            let (theme, tail) = (&rest[..cut], &rest[cut + mode.len()..]);
            for &screen in &screens {
                let id = START_SCREENS[screen].0;
                let at = match tail.strip_prefix(id) {
                    Some("") => None,
                    Some(more) => match more.strip_prefix('@').and_then(|ms| ms.parse().ok()) {
                        Some(ms) => Some(ms),
                        None => continue,
                    },
                    None => continue,
                };
                return (!theme.is_empty()).then(|| Self { style, theme: theme.to_string(), light, screen, at });
            }
        }
        None
    }
}

/// A Start preview's picture, with the sheet's box on its screen.
pub(crate) struct StartPicture {
    pub pixels: Vec<u8>,
    pub w: u32,
    pub h: u32,
    /// Where the sheet stands, which the tests check.
    #[cfg(test)]
    pub sheet: super::start::place::SheetBox,
}

/// Draws one Start preview: a plain wallpaper, the sheet standing on the
/// dock (sample apps, Start lit) as its window cuts it, `at` ms into its
/// rise in the theme's feel, or at rest.
pub(crate) fn start_picture(shot: &StartShot) -> windows::core::Result<StartPicture> {
    start_picture_in(shot, super::start::style::of(shot.style), true)
}

/// As [`start_picture`], drawn in `style` whichever the shot names, and with
/// the dock laid over the sheet's foot only when `dock` asks for it: the
/// dock shows the minute, so a picture without it stays the same all day.
pub(crate) fn start_picture_in(shot: &StartShot, style: &dyn super::start::style::Style, with_dock: bool) -> windows::core::Result<StartPicture> {
    use super::start::place::{Rect, sheet_box};
    let mode = if shot.light { nightsky_theme::Mode::Light } else { nightsky_theme::Mode::Dark };
    // The theme in the shot's style, whichever style the theme brings.
    let mut theme = nightsky_theme::resolve_for(&shot.theme, &[], mode).0.glazed(None);
    theme.start_style = shot.style;
    let theme = Arc::new(theme);
    let (_, w, h, scale) = START_SCREENS[shot.screen];
    let (vw, vh) = (w as f32 / scale, h as f32 / scale);
    // The dock, as it draws itself, in its own window along the bottom.
    let bar_h = ((dock::HEAD + 72.0) * scale) as u32;
    let mut bar = gfx::Offscreen::new(w, bar_h, scale)?;
    bar.set_theme(theme.clone());
    let mut dock = dock::Dock::new();
    // As Start's pictures were recorded: without the wallpaper's part.
    dock.set_look(&dock::Look { wallpaper: false, ..dock::Look::default() });
    dock.apply(dock::DockShow::Items(sample_apps()));
    dock.apply(dock::DockShow::Status(Box::new(sample_status())));
    dock.set_start_open(true);
    for _ in 0..240 {
        dock.step(1.0 / 120.0);
    }
    let docked = bar.render(|g| dock.draw(g, &mut |_, _| None))?;
    let bar_vh = bar_h as f32 / scale;
    let r = dock.bar_at_rest(theme.island_form, vw, bar_vh);
    let on_screen = Rect::new(r.left, vh - bar_vh + r.top, r.right - r.left, r.bottom - r.top);
    let screen = Rect::new(0.0, 0.0, vw, vh);
    let b = sheet_box(screen, scale, Some(on_screen), theme.island_form);
    // Fitted to the sample view, as Start fits itself as it opens.
    let b = style.fit(&b, &super::start::sample_view());
    // Stepped in the theme's feel, as on screen, lively.
    super::motion::set_feel(theme.motion, false);
    let mut view = super::start::sample_view();
    view.lively = true;
    let mut off = gfx::Offscreen::new(w, h, scale)?;
    off.set_theme(theme.clone());
    let backdrop = if shot.light { 0xC6CAD2 } else { 0x1C2230 };
    let mut pixels = super::start::render(&mut off, style, &b, screen, &view, shot.at.map(|ms| ms as f32), true, backdrop)?;
    if !with_dock {
        return Ok(StartPicture { pixels, w, h, #[cfg(test)] sheet: b });
    }
    // The dock over the sheet's foot, as its window is over Start's.
    let top = (h - bar_h) as usize;
    for (i, d) in docked.chunks_exact(4).enumerate() {
        let at = (top * w as usize + i) * 4;
        let keep = 255 - u32::from(d[3]);
        for c in 0..3 {
            pixels[at + c] = (u32::from(d[c]) + u32::from(pixels[at + c]) * keep / 255).min(255) as u8;
        }
    }
    Ok(StartPicture { pixels, w, h, #[cfg(test)] sheet: b })
}

/// The Start previews `which` asks for, as PNGs in `dir`: "all" (every style
/// in every theme and look, at 1366 and 2560), a style's id (that style the
/// same way), or preview names, comma-separated. Only the themes in `themes`,
/// when it names any. How many were written.
pub fn start_previews(dir: &std::path::Path, which: &str, themes: &[String]) -> windows::core::Result<usize> {
    use nightsky_theme::StartStyle;
    let mut shots: Vec<StartShot> = which.split(',').filter_map(|name| StartShot::parse(name.trim())).collect();
    let styles: Vec<StartStyle> = match which.trim() {
        "all" => StartStyle::ALL.to_vec(),
        id => StartStyle::parse(id).into_iter().collect(),
    };
    for style in styles {
        for pack in nightsky_theme::builtins().iter().filter(|p| themes.is_empty() || themes.contains(&p.id)) {
            for mode in &pack.modes {
                for screen in [0, 3] {
                    shots.push(StartShot { style, theme: pack.id.clone(), light: *mode == nightsky_theme::Mode::Light, screen, at: None });
                }
            }
        }
    }
    for shot in &shots {
        let picture = start_picture(shot)?;
        nightsky_win::image::save_png(&dir.join(format!("{}.png", shot.name())), &picture.pixels, picture.w, picture.h)?;
    }
    Ok(shots.len())
}
