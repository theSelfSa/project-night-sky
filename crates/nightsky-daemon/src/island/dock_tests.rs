use super::*;

/// A dock window's height, and somewhere on the bar in it.
const VH: f32 = HEAD + 72.0;
const ON_BAR: f32 = VH - 20.0;

fn app(key: &str) -> DockItem {
    DockItem { key: key.into(), name: key.into(), icon: String::new(), windows: vec![(1, "A window".into())], active: false, pinned: false, flashing: false, progress: None, elsewhere: false }
}

fn settle(dock: &mut Dock) {
    for _ in 0..240 {
        dock.step(1.0 / 120.0);
    }
}

#[test]
fn saying_the_same_again_asks_for_no_frame() {
    let mut dock = Dock::new();
    assert!(dock.apply(DockShow::Items(vec![app("a")])));
    settle(&mut dock);
    dock.dirty = false;
    assert!(!dock.apply(DockShow::Items(vec![app("a")])));
    assert!(!dock.apply(DockShow::Status(Box::default())));
    assert!(!dock.apply(DockShow::Hidden(Cover::Open)));
    assert!(!dock.dirty);
    // A spinner in a window's title is news for its preview, not for the bar.
    let mut titled = app("a");
    titled.windows[0].1 = "Another title".into();
    assert!(dock.apply(DockShow::Items(vec![titled])));
    assert!(!dock.dirty);
    let mut front = app("a");
    front.active = true;
    assert!(dock.apply(DockShow::Items(vec![front])));
    assert!(dock.dirty);
}

#[test]
fn a_flashing_app_pulses_a_few_times_then_holds_and_not_at_all_once_slid_away() {
    let mut dock = Dock::new();
    let mut flashing = app("a");
    flashing.flashing = true;
    dock.apply(DockShow::Items(vec![flashing.clone()]));
    settle(&mut dock);
    dock.dirty = false;
    assert!(dock.moving(), "pulsing takes every frame");
    assert!(dock.rest_ms() <= 16);
    // Its pulses done, it holds and asks for nothing.
    dock.slots[0].flash_since = Some(Instant::now() - std::time::Duration::from_millis((FLASH_MS * FLASH_PULSES * 2.0) as u64));
    assert!(!dock.moving(), "holding");
    dock.slots[0].flash_since = Some(Instant::now());
    dock.apply(DockShow::Hidden(Cover::Maximized));
    settle(&mut dock);
    dock.apply(DockShow::Status(Box::new(DockStatus { volume: 0.5, ..DockStatus::default() })));
    assert!(!dock.moving(), "nothing to see");
    assert!(dock.rest_ms() > 100 || until_next_minute() <= 100);
    dock.apply(DockShow::Hidden(Cover::Open));
    assert!(dock.moving(), "it comes back");
}

fn pin(key: &str) -> DockItem {
    DockItem { pinned: true, ..app(key) }
}

fn keys(dock: &Dock) -> Vec<String> {
    dock.slots.iter().map(|s| s.item.key.clone()).collect()
}

fn centre(dock: &Dock, part: Part) -> f32 {
    dock.at_rest(1600.0).0.iter().find(|c| c.part == part).unwrap().cx
}

#[test]
fn the_bar_takes_a_new_order_and_its_apps_glide_there() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![pin("a"), pin("b"), pin("c")]));
    dock.last_vw = 1600.0;
    settle(&mut dock);
    let a_was = centre(&dock, Part::App(0));
    dock.apply(DockShow::Items(vec![pin("c"), pin("a"), pin("b")]));
    assert_eq!(keys(&dock), ["c", "a", "b"]);
    // Drawn where it was, then gliding to its new place.
    let a = &dock.slots[1];
    assert!((centre(&dock, Part::App(1)) + a.shift.value - a_was).abs() < 0.5);
    assert!(dock.moving());
    settle(&mut dock);
    assert!(dock.slots.iter().all(|s| s.shift.value == 0.0));
    // A new pin between others goes where it's told, not on the end.
    dock.apply(DockShow::Items(vec![pin("c"), pin("new"), pin("a"), pin("b")]));
    assert_eq!(keys(&dock), ["c", "new", "a", "b"]);
}

#[test]
fn what_the_pointer_is_on_stays_on_its_app_when_another_goes() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a"), app("b")]));
    settle(&mut dock);
    dock.set_pointer(Some((centre(&dock, Part::App(1)), ON_BAR)), 1600.0);
    dock.apply(DockShow::Items(vec![app("b")]));
    settle(&mut dock);
    assert_eq!(keys(&dock), ["b"]);
    assert_eq!(dock.resting.map(|(p, _)| p), Some(Part::App(0)), "still on b, not on what took a's place");
    assert!(dock.lights.iter().any(|(p, l)| *p == Part::App(0) && l.target > 0.5));
}

/// The bar comes up as a heavy body: a Heavy open on whole device pixels, only
/// ever up, at its place on its time with one impact (a pixel above it for 33
/// ms), then still; it goes down as a Heavy close, eased in, gone on its time.
/// In every feel at 100%, 125% and 150%; Calm is there at once.
#[test]
fn the_bar_comes_up_as_a_heavy_body_and_goes_down_as_one() {
    use super::super::mass::{Class, IMPACT_MS, Move};
    use nightsky_theme::Motion;
    for motion in [Motion::Snap, Motion::Heavy, Motion::Glide, Motion::Quick] {
        for scale in [1.0f32, 1.25, 1.5] {
            motion::set_feel(motion, false);
            let mut dock = Dock::new();
            dock.last_scale = scale;
            dock.apply(DockShow::Items(vec![app("a")]));
            dock.reveal.snap(0.0);
            dock.reveal.to(1.0);
            let open = Move::new(Class::HeavyOpen);
            let frames = ((open.ms + IMPACT_MS + 50.0) / 1000.0 * 120.0) as usize;
            let mut seen = vec![dock.drop()];
            for _ in 0..frames {
                dock.reveal.step(1.0 / 120.0);
                seen.push(dock.drop());
            }
            let what = format!("{motion:?} at {scale}");
            assert!(seen.iter().all(|d| ((d * scale) - (d * scale).round()).abs() < 1e-3), "{what}: whole pixels: {seen:?}");
            assert!(seen.windows(2).all(|w| w[1] <= w[0] + 1e-4 || w[1] == 0.0), "{what}: only ever up, then back from its impact: {seen:?}");
            // On its place on its time: the impact's frame is the first at
            // or after it (Glide, with none: there by then).
            let frame = |k: usize| k as f32 * 1000.0 / 120.0;
            let due = (0..seen.len()).find(|&k| frame(k) >= open.ms - 1e-3).expect("its time comes");
            if motion == Motion::Glide {
                assert_eq!(seen[due], 0.0, "{what}: there on its time");
            } else {
                assert!(seen[due] < 0.0 && seen[..due].iter().all(|&d| d >= 0.0), "{what}: the impact on its time ({} ms), and not before: {seen:?}", open.ms);
            }
            let above: Vec<f32> = seen.iter().copied().filter(|&d| d < 0.0).collect();
            let impact = if motion == Motion::Glide { 0 } else { (IMPACT_MS / (1000.0 / 120.0)).ceil() as usize };
            assert!(above.len().abs_diff(impact) <= 1 && above.iter().all(|&d| (d * scale + 1.0).abs() < 1e-3), "{what}: one impact, a pixel above, for 33 ms: {above:?}");
            assert!(seen[seen.len() - 6..].iter().all(|&d| d == 0.0) && dock.reveal.settled(), "{what}: then still");
            // Down: eased in, gone on its time.
            dock.reveal.to(0.0);
            let close = Move::new(Class::HeavyClose);
            dock.reveal.step(close.ms * 0.25 / 1000.0);
            assert!(dock.drop() < 0.2 * (BAR + 8.0), "{what}: slow to go at first: {}", dock.drop());
            dock.reveal.step((close.ms * 0.75 + 0.01) / 1000.0);
            assert_eq!(dock.reveal.value, 0.0, "{what}: down on its time");
            assert!(dock.reveal.settled());
        }
    }
    motion::set_feel(Motion::Snap, true);
    let mut dock = Dock::new();
    dock.reveal.to(1.0);
    assert_eq!(dock.reveal.value, 1.0, "Calm: there at once");
    motion::set_feel(Motion::Snap, false);
}

/// The dock as each size and magnify setting draws it, off screen, written to
/// `NIGHTSKY_DOCK_PREVIEW_DIR` when it's set: at rest and with the pointer on the
/// third app, at 125% on 1600 DIPs, made-up apps with made-up square icons
/// (`dock-{name}.png`).
#[test]
fn dock_settings_previews() {
    use super::super::gfx::{Bitmaps, Offscreen};
    use nightsky_engine::Config;
    let Some(dir) = std::env::var_os("NIGHTSKY_DOCK_PREVIEW_DIR").map(std::path::PathBuf::from) else { return };
    // SAFETY: COM for this test thread, for writing the pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    std::fs::create_dir_all(&dir).unwrap();
    let t = Arc::new(nightsky_theme::resolve_for("bridge", &[], nightsky_theme::Mode::Dark).0);
    // A made-up icon, 256 pixels: a square with a diagonal of colour and a
    // dark border, so its edges show whether it was shrunk or blown up.
    let icon = |hue: u32| {
        let side = 256u32;
        let mut pixels = Vec::with_capacity((side * side * 4) as usize);
        for y in 0..side {
            for x in 0..side {
                let edge = x < 12 || y < 12 || x >= side - 12 || y >= side - 12;
                let d = ((x + y) * 255 / (2 * side)) as u8;
                let (r, g, b) = match hue % 3 { 0 => (255 - d, 90, d), 1 => (60, 255 - d, 160), _ => (d, 140, 255 - d) };
                pixels.extend_from_slice(&if edge { [20, 20, 20, 255] } else { [b, g, r, 255] });
            }
        }
        Art { pixels, width: side, height: side }
    };
    let arts: Vec<Art> = (0..6).map(icon).collect();
    // The sample apps and two more, each with an icon of its own.
    let mut items = super::super::tools::sample_apps();
    items.extend([app("Notes"), app("Paint")]);
    for (i, item) in items.iter_mut().enumerate() {
        item.icon = format!("made-up:{i}");
    }
    let (vw, scale) = (1600.0f32, 1.25f32);
    let looks = [
        ("as-it-came", ""),
        ("small-40-20-30", "height = 40\nicon = 20\ncell = 30\n"),
        ("large-64-40-60", "height = 64\nicon = 40\ncell = 60\n"),
        ("largest-72-48-96-magnify-200", "height = 72\nicon = 48\ncell = 96\nmagnify = 200\n"),
        ("magnify-100-none", "magnify = 100\n"),
        ("magnify-160", "magnify = 160\n"),
        ("magnify-200-reach-150", "magnify = 200\nreach = 150\n"),
        ("magnify-160-cosine", "magnify = 160\ncurve = \"cosine\"\n"),
        ("magnify-160-linear", "magnify = 160\ncurve = \"linear\"\n"),
        ("magnify-160-exponential", "magnify = 160\ncurve = \"exponential\"\n"),
        ("magnify-160-spacing-0", "magnify = 160\nspacing = 0\n"),
        ("magnify-160-spacing-50", "magnify = 160\nspacing = 50\n"),
        ("magnify-160-apps-only-on-start", "magnify = 160\nmagnify_parts = \"apps\"\n"),
    ];
    let mut readme = String::from("# The dock's size and magnify settings, drawn off screen\n\nEach picture is Project Night Sky's dock in Bridge (dark) at 125% on a 1600-DIP-wide window, drawn by `island::dock::tests::dock_settings_previews` with made-up apps and made-up square icons, on a transparent background (no desktop behind it). Its top half is the dock at rest; the bottom half has the pointer on the third app (on Start for the apps-only one), settled, with the name over it. Nothing on screen was captured.\n\n| Picture | `[dock]` |\n| --- | --- |\n");
    for (name, toml) in looks {
        let look = Look::of(&Config::parse(&format!("[dock]\n{toml}")).unwrap().dock);
        super::super::art::set_dock_icon(look.largest_icon());
        let side = (super::super::art::icon_dips() * scale).ceil() as u32;
        let vh = look.tall();
        let (pw, ph) = ((vw * scale) as u32, (vh * scale) as u32);
        let mut both: Vec<u8> = Vec::with_capacity((pw * ph * 8) as usize);
        for pointed in [false, true] {
            let mut dock = Dock::new();
            dock.set_look(&look);
            dock.apply(DockShow::Items(items.clone()));
            dock.apply(DockShow::Status(Box::new(super::super::tools::sample_status())));
            settle(&mut dock);
            if pointed {
                let on = if toml.contains("apps\"") { Part::Start } else { Part::App(2) };
                dock.set_pointer(Some((centre(&dock, on), vh - 20.0)), vw);
                settle(&mut dock);
            }
            let mut off = Offscreen::new(pw, ph, scale).unwrap();
            off.set_theme(t.clone());
            let mut bitmaps: Bitmaps<String> = Bitmaps::new(16);
            let keys: Vec<String> = dock.slots.iter().map(|s| s.item.icon.clone()).collect();
            // Twice: the first frame sets where the name goes, which then settles.
            let mut pixels = Vec::new();
            for _ in 0..2 {
                pixels = off
                    .render(|g| {
                        dock.draw(g, &mut |g, key| {
                            let i = keys.iter().position(|k| k == key)?;
                            let (bitmap, w, h) = bitmaps.small(g, key, &arts[i % arts.len()], side)?;
                            assert!(w >= (look.largest_icon() * scale).floor() as u32, "{name}: made at {w}, drawn up to {}", look.largest_icon() * scale);
                            Some((bitmap, w, h, 1.0))
                        });
                    })
                    .unwrap();
                settle(&mut dock);
            }
            both.extend_from_slice(&pixels);
        }
        nightsky_win::image::save_png(&dir.join(format!("dock-{name}.png")), &both, pw, ph * 2).unwrap();
        readme.push_str(&format!("| `dock-{name}.png` | {} |\n", if toml.is_empty() { "nothing: as it came".to_string() } else { toml.trim().replace('\n', ", ") }));
    }
    super::super::art::set_dock_icon(0.0);
    std::fs::write(dir.join("README.md"), readme).unwrap();
}

/// The Start button, as the dock draws it, written to `NIGHTSKY_PREVIEW_DIR` when
/// it's set, at 125% and enlarged 3x: at rest, under the pointer, with Start
/// open and pressed, in Bridge, Washi, Graphite and Sortie; strips of the open
/// and the close, a frame every 8 ms
/// (`start-button-{theme}-{open|close}-every8ms-x3.png`); and the dock with it
/// beside app icons on 2560 x 1600 at 125% and 1366.
#[test]
fn plate_gear_previews() {
    use super::super::drive::{Drawn, draw};
    use super::super::gfx::Offscreen;
    let Some(dir) = std::env::var_os("NIGHTSKY_PREVIEW_DIR").map(std::path::PathBuf::from) else { return };
    // SAFETY: COM for this test thread, for writing the pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    std::fs::create_dir_all(&dir).unwrap();
    let scale = 1.25f32;
    let x3 = |pixels: &[u8], pw: u32, ph: u32| {
        let mut big = Vec::with_capacity((pw * ph * 36) as usize);
        for y in 0..ph * 3 {
            for x in 0..pw * 3 {
                let i = (((y / 3) * pw + x / 3) * 4) as usize;
                big.extend_from_slice(&pixels[i..i + 4]);
            }
        }
        big
    };
    let themes = [("bridge", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light), ("graphite", nightsky_theme::Mode::Dark), ("sortie", nightsky_theme::Mode::Dark)];
    for (id, mode) in themes {
        let t = Arc::new(nightsky_theme::resolve_for(id, &[], mode).0);
        // At rest, under the pointer (a tooth on, swollen, the lamp up), open
        // (a turn on, the lamp lit) and pressed (sunk and darker).
        let states = [("rest", Drawn { turned: 0.0, lamp: 0.0, smear: 0.0 }, 1.0f32, 0.0f32), ("hover", Drawn { turned: 1.0, lamp: 0.5, smear: 0.0 }, 1.24, 0.0), ("open", Drawn { turned: 0.0, lamp: super::super::drive::LAMP_OPEN, smear: 0.0 }, 1.0, 0.0), ("pressed", Drawn { turned: 1.0, lamp: 0.5, smear: 0.0 }, 1.24, 1.0)];
        let (dw, dh) = (states.len() as f32 * 60.0, 60.0);
        let (pw, ph) = ((dw * scale) as u32, (dh * scale) as u32);
        let mut off = Offscreen::new(pw, ph, scale).unwrap();
        off.set_theme(t.clone());
        let pixels = off
            .render(|g| {
                g.begin();
                g.fill_round(rect(0.0, 0.0, dw, dh), 0.0, t.panel, 1.0);
                for (k, (_, d, swell, pressed)) in states.iter().enumerate() {
                    let sink = super::super::mass::on_pixels(super::super::mass::PRESS_SINK * pressed, scale);
                    draw(g, 30.0 + k as f32 * 60.0, 30.0 + sink, ICON * swell, *d);
                    super::super::drive::darken(g, 30.0 + k as f32 * 60.0, 30.0 + sink, ICON * swell, super::super::mass::PRESS_DARKEN * pressed);
                }
            })
            .unwrap();
        nightsky_win::image::save_png(&dir.join(format!("plate-gear-{id}-x3.png")), &x3(&pixels, pw, ph), pw * 3, ph * 3).unwrap();
    }
    // The open and the close, a frame every 8 ms, ten to a row: the open asked
    // at 0 (the press shows at once), Start's first composed frame 24 ms later
    // (its power-on, the gear's turn on the cut's own move, the press let up),
    // the lock-on at 224; the close from its first frame. Under each frame a
    // bar as long as its time: the theme's accent while it moves, its "good"
    // colour once it stands (the open from 264 ms: the lock-on and the catch;
    // the close from 100). The open runs on to 352 ms, past the lamp's flash
    // (to 344).
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    const FIRST: u64 = 24;
    for (id, mode) in themes {
        let t = Arc::new(nightsky_theme::resolve_for(id, &[], mode).0);
        for (moment, last, still) in [("open", 352u64, FIRST as f32 + super::super::start::boot::REVEAL_MS + super::super::drive::CATCH_MS), ("close", 160, super::super::start::boot::SHUT_MS)] {
            let mut dock = Dock::new();
            let asked = Instant::now();
            if moment == "open" {
                dock.answer_start();
                dock.set_ours_open(true);
                dock.set_powered(Some(asked + std::time::Duration::from_millis(FIRST)));
            } else {
                dock.set_ours_open(true);
                dock.set_powered(Some(asked - std::time::Duration::from_secs(2)));
                dock.set_ours_open(false);
            }
            let times: Vec<u64> = (0..=last / 8).map(|k| k * 8).collect();
            const COLS: usize = 10;
            let rows = times.len().div_ceil(COLS);
            let (cell, bar) = (48.0f32, 4.0f32);
            let (dw, dh) = (COLS as f32 * cell, rows as f32 * (cell + bar + 2.0));
            let (pw, ph) = ((dw * scale) as u32, (dh * scale) as u32);
            let mut off = Offscreen::new(pw, ph, scale).unwrap();
            off.set_theme(t.clone());
            let pixels = off
                .render(|g| {
                    g.begin();
                    g.fill_round(rect(0.0, 0.0, dw, dh), 0.0, t.panel, 1.0);
                    for (k, &ms) in times.iter().enumerate() {
                        let now = asked + std::time::Duration::from_millis(ms);
                        let (x, y) = ((k % COLS) as f32 * cell, (k / COLS) as f32 * (cell + bar + 2.0));
                        let pressed = dock.start_pressed(now);
                        let sink = super::super::mass::on_pixels(super::super::mass::PRESS_SINK * pressed, scale);
                        draw(g, x + cell / 2.0, y + cell / 2.0 + sink, ICON, dock.drive.frame(now));
                        super::super::drive::darken(g, x + cell / 2.0, y + cell / 2.0 + sink, ICON, super::super::mass::PRESS_DARKEN * pressed.clamp(0.0, 1.0));
                        let colour = if ms as f32 >= still { t.good } else { t.accent };
                        g.fill_round(rect(x + 2.0, y + cell, (cell - 4.0) * ms as f32 / last as f32, bar), 0.0, colour, 1.0);
                    }
                })
                .unwrap();
            nightsky_win::image::save_png(&dir.join(format!("start-button-{id}-{moment}-every8ms-x3.png")), &x3(&pixels, pw, ph), pw * 3, ph * 3).unwrap();
        }
    }
    // The dock: the button beside app icons, on a wide screen at 125% and on 1366 at 100%.
    for (id, mode) in [themes[0], themes[1], themes[3]] {
        let t = Arc::new(nightsky_theme::resolve_for(id, &[], mode).0);
        for (name, w, s) in [("2560x1600@125", 2560u32, 1.25f32), ("1366", 1366, 1.0)] {
            let bh = ((HEAD + 72.0) * s) as u32;
            let mut bar = Offscreen::new(w, bh, s).unwrap();
            bar.set_theme(t.clone());
            let mut dock = Dock::new();
            dock.apply(DockShow::Items(super::super::tools::sample_apps()));
            dock.apply(DockShow::Status(Box::new(super::super::tools::sample_status())));
            settle(&mut dock);
            let pixels = bar.render(|g| dock.draw(g, &mut |_, _| None)).unwrap();
            nightsky_win::image::save_png(&dir.join(format!("dock-start-{id}-{name}.png")), &pixels, w, bh).unwrap();
        }
    }
}

/// The Start button's gear turns a tooth under the pointer, a turn as Project Night Sky's
/// Start powers on (from its first composed frame) and half a turn back as it
/// closes, a tooth a click of Start's; a press sinks the button and turns
/// nothing; and it stands still with Windows' Start up.
#[test]
fn the_start_gear_turns_by_the_teeth_each_thing_asks() {
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    let land = |dock: &Dock| dock.drive.landing();
    dock.set_start_open(true);
    assert_eq!(land(&dock), 0.0, "Windows' Start turns nothing");
    dock.set_start_open(false);
    dock.set_pointer(Some((centre(&dock, Part::Start), ON_BAR)), 1600.0);
    assert_eq!(land(&dock), 1.0, "a tooth under the pointer");
    assert!(dock.moving(), "and it asks for a frame");
    dock.set_pointer(Some((centre(&dock, Part::Start) + 2.0, ON_BAR)), 1600.0);
    assert_eq!(land(&dock), 1.0, "once, on arriving");
    dock.press_with(1600.0, VH, (centre(&dock, Part::Start), ON_BAR), Button::Left, Mods::default());
    assert_eq!(land(&dock), 1.0, "a press turns nothing (R11): it sinks the button");
    assert!(dock.start_pressed(Instant::now()) == 1.0, "pressed in");
    let turn = f32::from(super::super::drive::TEETH);
    dock.set_ours_open(true);
    dock.set_powered(Some(Instant::now()));
    assert_eq!(land(&dock), 1.0 + turn, "a whole turn as Start opens");
    dock.set_shaft(0);
    assert_eq!(land(&dock), 1.0 + turn, "Start's first shaft is where it stands");
    dock.set_shaft(2);
    assert_eq!(land(&dock), 3.0 + turn, "a tooth a click");
    dock.set_shaft(1);
    assert_eq!(land(&dock), 2.0 + turn);
    dock.set_ours_open(false);
    assert_eq!(land(&dock), 2.0 + turn / 2.0, "half a turn back as it closes");

    // The open's spin: the cut's own Heavy open, from Start's first composed
    // frame: slow to start, forward only, on its teeth exactly at the lock-on
    // (200 ms); then the catch, an eighth of a tooth on and back, standing from
    // 240 ms. Every frame while it moves.
    let mut drive = super::super::drive::Drive::new();
    let at = Instant::now();
    drive.set_open(true, at);
    let ms = |m: u64| at + std::time::Duration::from_millis(m);
    let lock = super::super::start::boot::LOCK_MS as usize;
    let seen: Vec<f32> = (0..400).map(|m| drive.frame(ms(m)).turned).collect();
    assert!(seen[..=lock].windows(2).all(|w| w[1] >= w[0] - 1e-5), "only ever forward up to the lock-on");
    assert!(seen[..lock].iter().all(|&t| t < turn), "short of its teeth until the lock-on");
    assert_eq!(seen[lock], turn, "on its teeth exactly on the lock-on frame");
    let changes = seen[..=lock].windows(2).filter(|w| (w[0] - w[1]).abs() > 1e-4).count();
    assert!(changes >= 190, "every frame, not held: {changes} changes in its 200 ms");
    assert!(seen[30] < 0.06 * turn, "slow to start (inertia): {} at 30 ms", seen[30]);
    assert!(seen[100] > 0.4 * turn && seen[100] < 0.6 * turn, "at speed through the middle: {}", seen[100]);
    let over = seen[lock..].iter().fold(0.0f32, |m, &t| m.max(t - turn));
    assert!((over - super::super::drive::CATCH).abs() < 0.01, "the catch: an eighth of a tooth on: {over}");
    let still = lock + super::super::drive::CATCH_MS as usize;
    assert!(still <= 240, "standing by 240 ms");
    assert!(seen[still..].iter().all(|&t| t == turn), "and back on its teeth, nothing after: {:?}", &seen[still - 3..still + 3]);
    assert!(drive.next_ms(ms(100)).is_some_and(|w| w <= 16), "a frame at a time while it moves");
    // Its lamp snaps on at the lock-on and flashes, decaying as light does.
    assert_eq!(drive.frame(ms(199)).lamp, 0.0, "dark until the lock-on");
    assert!(drive.frame(ms(200)).lamp > super::super::drive::LAMP_OPEN + 0.5, "lit at once, with the flash");
    assert_eq!(drive.frame(ms(320)).lamp, super::super::drive::LAMP_OPEN, "the flash gone by 320 ms: no 300 ms fade");
    // The close: half a turn back on the cut's Heavy close, by 100 ms;
    // the lamp out at once.
    let at = ms(1000);
    drive.set_open(false, at);
    let close = |m: u64| drive.frame(at + std::time::Duration::from_millis(m));
    assert!(close(50).turned > turn - 0.3 * turn / 2.0, "slow to start, as the cut's close: {}", close(50).turned);
    assert!(close(99).turned > turn / 2.0, "still on its way at 99 ms");
    assert_eq!(close(100).turned, turn / 2.0);
    assert_eq!(close(1).lamp, 0.0, "the lamp out at once");
}

/// The dock gear has no tail: each of its moves lands on its teeth exactly at
/// its end, in every feel, and from there no frame differs and it asks for
/// none. A tooth under the pointer, a dial click and the idle tooth are Detents
/// (the feel's time, 8% of the step past and back); Start's open is the cut's
/// Heavy open and its catch (real time, an eighth of a tooth past and back);
/// its close the cut's Heavy close (real time, never past).
#[test]
fn the_dock_gear_lands_every_move_on_time_with_no_tail() {
    use super::super::drive::Drive;
    use super::super::motion::{feel, set_feel};
    use nightsky_theme::Motion;
    let ms = |at: Instant, m: f32| super::super::drive::after(at, m);
    for motion in [Motion::Snap, Motion::Heavy, Motion::Glide, Motion::Quick] {
        set_feel(motion, false);
        let f = feel();
        let _ = f;
        let detent = super::super::mass::Move::new(super::super::mass::Class::Detent).ms;
        let (open, catch) = (super::super::start::boot::REVEAL_MS + super::super::drive::CATCH_MS, super::super::drive::CATCH);
        // Each move, how long it's meant to take (real ms), how far, and how far past it goes (teeth).
        let moves: [(&str, fn(&mut Drive, Instant), f32, f32, f32); 5] = [
            ("a tooth under the pointer", |d, at| d.set_hot(true, at), detent, 1.0, 0.08),
            ("a dial click", |d, at| { d.set_shaft(0, at); d.set_shaft(1, at) }, detent, 1.0, 0.08),
            ("Start's open", |d, at| d.set_open(true, at), open, f32::from(super::super::drive::TEETH), catch),
            ("Start's close", |d, at| { d.set_open(true, at - std::time::Duration::from_secs(2)); d.set_open(false, at) }, super::super::start::boot::SHUT_MS, -f32::from(super::super::drive::TEETH) / 2.0, 0.0),
            ("the idle tooth", |d, at| { assert!(d.idle(at + super::super::drive::IDLE_EVERY, || 0)) }, detent, 1.0, 0.08),
        ];
        for (what, start, lasts, by, past) in moves {
            let mut d = Drive::new();
            let at = Instant::now();
            let from = d.landing();
            start(&mut d, at);
            let at = if what == "the idle tooth" { at + super::super::drive::IDLE_EVERY } else { at };
            let to = d.landing();
            assert!((to - from - by).abs() < 1e-4 || what == "Start's close", "{motion:?} {what}: {from} to {to}");
            let seen: Vec<f32> = (0..=((lasts + 200.0) as u32)).map(|m| d.frame(ms(at, m as f32)).turned).collect();
            let ahead = by.signum();
            // Forward to its mark; past it by its overtravel at most, and back.
            let mark = seen.iter().position(|&t| (t - to) * ahead >= 0.0).expect("it reaches its teeth");
            assert!(seen[..=mark].windows(2).all(|w| (w[1] - w[0]) * ahead >= -1e-5), "{motion:?} {what}: never back on its way: {seen:?}");
            let most = seen.iter().fold(0.0f32, |m, &t| m.max((t - to) * ahead));
            assert!(most <= past + 1e-4 && (past == 0.0 || most > past * 0.9), "{motion:?} {what}: {most} teeth past its teeth, not {past}");
            let end = lasts.ceil() as usize;
            assert!(seen[end..].iter().all(|&t| t == to), "{motion:?} {what}: on its teeth by {lasts:.0} ms, nothing after: {:?}", &seen[end.saturating_sub(3)..end + 3]);
            assert!(seen[(lasts * 0.8) as usize] != to, "{motion:?} {what}: still on its way at 80% of its time");
            // Drawn there, it asks for no frame (the lamp aside, which only fades).
            let done = ms(at, lasts + 300.0);
            d.drew(d.frame(done), done);
            assert!(!d.wants_frame(ms(at, lasts + 301.0)) && d.next_ms(ms(at, lasts + 301.0)).is_none(), "{motion:?} {what}: asks for nothing after");
        }
    }
    set_feel(Motion::Snap, false);
}

/// The gear waits for Start's power-on: asked to open, it stands; from Start's
/// first composed frame it turns, on the cut's own move, and it reaches its
/// teeth on the very frame Start locks on: the impact's (its console a pixel
/// down) and the lamps', at 60 and 120 Hz, however late that first frame comes,
/// in every feel.
#[test]
fn the_dock_gear_stops_on_the_lock_on_frame() {
    use super::super::start::{Machine, boot};
    use nightsky_theme::Motion;
    let turn = f32::from(super::super::drive::TEETH);
    for motion in [Motion::Snap, Motion::Heavy, Motion::Glide, Motion::Quick] {
        motion::set_feel(motion, false);
        for (hz, late) in [(60.0f32, 15.0f32), (60.0, 48.0), (120.0, 22.0), (120.0, 90.0)] {
            let mut dock = Dock::new();
            let asked = Instant::now();
            dock.set_ours_open(true);
            let was = dock.drive.landing();
            assert_eq!(dock.drive.frame(asked + std::time::Duration::from_millis(30)).turned, was, "{motion:?}: it stands until Start's first frame");
            dock.set_powered(None);
            assert_eq!(dock.drive.landing(), was, "{motion:?}: still, while that frame isn't composed");
            // The first composed frame, `late` ms after the open was asked for.
            let first = super::super::drive::after(asked, late);
            dock.set_powered(Some(first));
            assert_eq!(dock.drive.landing(), was + turn, "{motion:?}: a whole turn from then");
            let mut m = Machine::new();
            m.open(false);
            let frame = 1.0 / hz;
            let (mut lock, mut impact, mut stop) = (None, None, None);
            for k in 0..((400.0 * hz / 1000.0) as u32) {
                if k > 0 {
                    m.step(frame);
                }
                // The frame's time, as Start's clock has it.
                let at = first + std::time::Duration::from_secs_f64(f64::from(m.on()) / 1000.0);
                if lock.is_none() && boot::lamps_on(super::super::start::boot_at(m.on(), false)) {
                    lock = Some(k);
                }
                if impact.is_none() && boot::drop_px(m.on()) > 0.0 {
                    impact = Some(k);
                }
                if stop.is_none() && dock.drive.frame(at).turned >= was + turn {
                    stop = Some(k);
                }
            }
            let (lock, stop) = (lock.expect("it locks on"), stop.expect("the gear stops"));
            assert_eq!(stop, lock, "{motion:?} {hz} Hz, first frame {late} ms late: the gear on its teeth on frame {stop}, the lamps on frame {lock}");
            if motion != Motion::Glide {
                assert_eq!(impact, Some(stop), "{motion:?} {hz} Hz: the impact on the gear's frame");
            } else {
                assert_eq!(impact, None, "Glide: no impact, its flash only");
            }
        }
    }
    motion::set_feel(Motion::Snap, false);
}

/// At rest the gear ticks a tooth every 12 s, never while the pointer is on it
/// or Start is open, and none once the PC has been untouched for 5 minutes;
/// input brings it back. Between ticks it asks for no frame.
#[test]
fn the_idle_tooth_comes_every_12_s_and_stops_after_5_minutes_untouched() {
    use super::super::drive::{Drive, IDLE_EVERY, IDLE_UNTIL_MS};
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let mut drive = Drive::new();
    let t0 = Instant::now();
    let s = |n: u64| t0 + std::time::Duration::from_secs(n);
    assert!(!drive.idle(s(5), || 0), "not before 12 s");
    assert!(drive.idle_wake_ms(s(5)).is_some_and(|ms| (6_900..=7_000).contains(&ms)), "it wakes when one's due: {:?}", drive.idle_wake_ms(s(5)));
    assert!(drive.idle(s(12) + std::time::Duration::from_millis(5), || 1_000), "a tooth at 12 s");
    assert_eq!(drive.landing(), 1.0);
    let d = drive.frame(s(13));
    drive.drew(d, s(13));
    // Between ticks: nothing to draw, no frame asked for.
    assert!(!drive.wants_frame(s(20)) && drive.next_ms(s(20)).is_none(), "no frames between ticks");
    assert!(!drive.idle(s(20), || 1_000));
    assert!(drive.idle(s(25), || IDLE_UNTIL_MS - 1), "still touched within 5 minutes");
    let d = drive.frame(s(26));
    drive.drew(d, s(26));
    assert!(!drive.idle(s(38), || IDLE_UNTIL_MS), "none once untouched for 5 minutes");
    assert!(!drive.idle(s(51), || IDLE_UNTIL_MS + 12_000));
    assert_eq!(drive.landing(), 2.0);
    assert!(!drive.wants_frame(s(60)), "and nothing drawn for it");
    assert!(drive.idle(s(64), || 300), "input brings it back");
    // Never under the pointer, or with Start open.
    let d = drive.frame(s(65));
    drive.drew(d, s(65));
    drive.set_hot(true, s(65));
    let d = drive.frame(s(66));
    drive.drew(d, s(66));
    assert!(!drive.idle(s(65) + IDLE_EVERY * 2, || 0), "not under the pointer");
    drive.set_hot(false, s(90));
    drive.set_open(true, s(90));
    let d = drive.frame(s(91));
    drive.drew(d, s(91));
    assert!(!drive.idle(s(90) + IDLE_EVERY * 2, || 0), "not with Start open");
    assert!(drive.idle_wake_ms(s(120)).is_none(), "and it doesn't wake for one");
}

/// A dock with apps on it and its status known, at rest, its clock stopped.
fn at_rest_with_apps() -> Dock {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(super::super::tools::sample_apps()));
    dock.apply(DockShow::Status(Box::new(super::super::tools::sample_status())));
    settle(&mut dock);
    dock.read_clock();
    dock.clock_at = Some(Instant::now() + std::time::Duration::from_secs(3600));
    dock
}

/// The gear turning on its own draws its cell alone, and what's on show
/// is, pixel for pixel, what drawing the whole dock again would be.
#[test]
fn the_gear_alone_draws_the_same_dock_as_all_of_it() {
    use super::super::drive::{Drawn, LAMP_OPEN};
    use super::super::gfx::Offscreen;
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let frames = [Drawn { turned: 0.31, lamp: 0.2, smear: 0.0 }, Drawn { turned: 0.77, lamp: LAMP_OPEN + 0.6, smear: 2.4 }, Drawn { turned: 1.08, lamp: 0.6, smear: 0.0 }, Drawn { turned: 1.0, lamp: 0.0, smear: 0.0 }];
    for (id, mode) in [("bridge", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light), ("graphite", nightsky_theme::Mode::Dark), ("sortie", nightsky_theme::Mode::Dark)] {
        let theme = Arc::new(nightsky_theme::resolve_for(id, &[], mode).0);
        for scale in [1.0f32, 1.25, 1.5] {
            let (w, h) = ((1600.0 * scale) as u32, ((HEAD + 72.0) * scale) as u32);
            let screen = || {
                let mut s = Offscreen::new(w, h, scale).unwrap();
                s.set_theme(theme.clone());
                s
            };
            let (mut parts, mut whole) = (screen(), screen());
            let mut dock = at_rest_with_apps();
            parts.render(|g| dock.draw(g, &mut |_, _| None)).unwrap();
            for d in frames {
                dock.drive.hold(Some(d));
                assert!(dock.moving() && !dock.moves(), "{id}: only the gear");
                dock.step(0.008);
                assert!(dock.gear_alone(parts.gfx()).is_some(), "{id}: it draws alone");
                let alone = parts.render(|g| dock.draw(g, &mut |_, _| None)).unwrap();
                assert!(!dock.moving(), "{id}: drawn");
                dock.repaint();
                dock.step(0.008);
                assert!(dock.gear_alone(whole.gfx()).is_none(), "{id}: all of it asked for");
                let all = whole.render(|g| dock.draw(g, &mut |_, _| None)).unwrap();
                assert!(alone == all, "{id} at {scale}: {d:?}");
            }
        }
    }
}

/// Whatever else changes with the gear is drawn: anything that moved in
/// the step, a new minute, the pointer on the bar, another window size.
#[test]
fn the_gear_draws_alone_only_while_nothing_else_does() {
    use super::super::drive::Drawn;
    use super::super::gfx::Offscreen;
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let mut bar = Offscreen::new(1600, (HEAD + 72.0) as u32, 1.0).unwrap();
    let turning = Drawn { turned: 0.4, lamp: 0.0, smear: 0.0 };
    type Change = fn(&mut Dock);
    let changes: [(&str, Change, bool); 6] = [
        ("nothing", |_| {}, true),
        ("a repaint", Dock::repaint, false),
        ("the clock", |d| d.minute = d.minute.wrapping_add(1), false),
        ("the pointer", |d| d.set_pointer(Some((800.0, 100.0)), 1600.0), false),
        ("an app opening", |d| { d.apply(DockShow::Items(vec![app("another")])); }, false),
        ("the window's width", |d| d.last_vw = 1200.0, false),
    ];
    for (what, change, alone) in changes {
        let mut dock = at_rest_with_apps();
        bar.render(|g| dock.draw(g, &mut |_, _| None)).unwrap();
        dock.drive.hold(Some(turning));
        change(&mut dock);
        // A step so long that all of it settles: its last frame is still owed.
        dock.step(5.0);
        assert_eq!(dock.gear_alone(bar.gfx()).is_some(), alone, "{what}");
    }
}

/// What a frame of the idle tooth costs, all of the dock and the gear
/// alone, shown through a swapchain as the dock's window is:
/// `cargo test -p nightsky-daemon --release -- --ignored --nocapture what_a_tooth_costs`.
#[test]
#[ignore = "timings, for a person to read"]
fn what_a_tooth_costs() {
    use super::super::drive::Drawn;
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let g = super::super::gfx::Gfx::for_composition(2560, ((HEAD + 72.0) * 1.25) as u32, 1.25, false).unwrap();
    let mut dock = at_rest_with_apps();
    let cpu = || {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        // SAFETY: our own process's times, into locals.
        unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) }.unwrap();
        let ms = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)) as f64 / 10_000.0;
        ms(k) + ms(u)
    };
    for (what, all) in [("warming up", true), ("all of it", true), ("the gear alone", false)] {
        const FRAMES: u32 = 300;
        let (before, at) = (cpu(), Instant::now());
        for i in 0..FRAMES {
            dock.drive.hold(Some(Drawn { turned: i as f32 * 0.07, lamp: 0.2, smear: 0.0 }));
            if all {
                dock.repaint();
            }
            dock.step(0.016);
            dock.draw(&g, &mut |_, _| None);
            g.end().unwrap();
        }
        println!("{what:<15} {:.2} ms of processor a frame, {:.2} ms from one to the next", (cpu() - before) / f64::from(FRAMES), at.elapsed().as_secs_f64() * 1000.0 / f64::from(FRAMES));
    }
}

/// A dock at rest asks for no frame, and wakes for the gear's next tooth (or
/// the clock) rather than every frame.
#[test]
fn a_dock_at_rest_asks_for_no_frames_between_ticks() {
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    dock.finished_frame();
    assert!(!dock.moving(), "nothing to draw at rest");
    let minute = until_next_minute();
    let rest = dock.rest_ms();
    // In a minute's last second the minute is less than a second away.
    assert!((rest > 1_000 || rest + 50 >= minute) && rest <= IDLE_MS, "it sleeps until the next tooth or the minute: {rest} ms ({minute} ms to the minute)");
}
const IDLE_MS: u32 = 12_000;

unsafe extern "system" fn plain(hwnd: windows::Win32::Foundation::HWND, msg: u32, wparam: windows::Win32::Foundation::WPARAM, lparam: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
    // SAFETY: default handling for the test's own window.
    unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// What's on the screen in `(x, y, w, h)` (pixels), as BGRA rows.
fn grab(x: i32, y: i32, w: i32, h: i32) -> Vec<u8> {
    use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject};
    let mut out = vec![0u8; (w * h * 4) as usize];
    // SAFETY: a copy of the screen into a bitmap of our own, read back and let go.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bitmap.into());
        let _ = BitBlt(dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        GetDIBits(dc, bitmap, 0, h as u32, Some(out.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
    }
    for px in out.chunks_exact_mut(4) {
        px[3] = 255;
    }
    out
}

/// A real dock window of its own, on the main screen at its own scale, shown no-activate a little above where the dock stands (the installed one is left
/// alone), over an opaque backdrop of the test's own so nothing behind it shows: in Bridge and Washi, Lively, the Start gear at rest, through Night Sky Start's
/// spin-up (no pointer: the open is told to the dock as the overlay tells it) and its close, and in Bridge an idle tooth. Pictures of the bar alone go to
/// `R6_CAPTURE_DIR`: `R6_CAPTURE_DIR=<a folder of your own> cargo test -p nightsky-daemon --release -- --ignored live_the_start_gear_on_a_real_dock --nocapture
/// --test-threads=1`. It prints how many frames each part asked for and what they cost.
#[test]
#[ignore = "live: shows a dock of its own no-activate on the main screen for about 25 seconds and saves pictures of its bar to R6_CAPTURE_DIR; never takes the keyboard or moves the pointer"]
fn live_the_start_gear_on_a_real_dock() {
    use windows::Win32::Graphics::Gdi::CreateSolidBrush;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, TranslateMessage, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP};
    use windows::core::w;
    let Some(dir) = std::env::var_os("R6_CAPTURE_DIR").map(std::path::PathBuf::from) else {
        panic!("set R6_CAPTURE_DIR to a folder of your own: the pictures go nowhere else");
    };
    std::fs::create_dir_all(&dir).expect("R6_CAPTURE_DIR");
    // SAFETY: as nightskyd's main does, before any window.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let _queue = super::super::gfx::dispatcher_queue();
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let place = super::super::place::dock_place(1.0);
    let (vw, vh) = (place.w as f32 / place.scale, place.h as f32 / place.scale);
    // Well above the installed dock, so the two never meet.
    let (x, y) = (place.x, place.y - (180.0 * place.scale) as i32);
    println!("main screen dock place: {}x{} px at scale {}", place.w, place.h, place.scale);
    // SAFETY: windows of the test's own, made here and taken down below.
    let backdrop = unsafe {
        let instance = GetModuleHandleW(None).unwrap();
        let class = w!("NightSky-dock-live-backdrop");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: instance.into(), lpszClassName: class, hbrBackground: CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x0030_221C)), ..Default::default() });
        CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST, class, w!("Project Night Sky dock live backdrop"), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance.into()), None).unwrap()
    };
    let window = super::super::windows::input_window(w!("NightSky-dock-live-test"), Some(plain)).expect("a dock window");
    let mut surface = super::super::surface::Surface::new("dock-live", Some(window));
    let pump = || {
        let mut msg = MSG::default();
        // SAFETY: the usual message pump, on this thread.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    };
    let mut report = Vec::new();
    for (id, mode, idle) in [("bridge", nightsky_theme::Mode::Dark, true), ("washi", nightsky_theme::Mode::Light, false)] {
        let theme = Arc::new(nightsky_theme::resolve_for(id, &[], mode).0);
        surface.release();
        surface.open(place.w, place.h, place.scale, Some(&theme));
        let mut dock = Dock::new();
        dock.apply(DockShow::Items(super::super::tools::sample_apps()));
        dock.apply(DockShow::Status(Box::new(super::super::tools::sample_status())));
        // The bar, in pixels on the screen, once its apps are in, and the
        // backdrop just round it, under the dock's window.
        for _ in 0..240 {
            dock.step(1.0 / 120.0);
        }
        let bar = dock.bar_at_rest(theme.island_form, vw, vh);
        let pad = (6.0 * place.scale) as i32;
        let (bx, by) = (x + (bar.left * place.scale) as i32 - pad, y + (bar.top * place.scale) as i32 - pad);
        let (bw, bh) = (((bar.right - bar.left) * place.scale) as i32 + 2 * pad, ((bar.bottom - bar.top) * place.scale) as i32 + 2 * pad);
        super::super::surface::show_window(backdrop, bx, by, bw, bh);
        surface.show_at(x, y, place.w as i32, place.h as i32);
        // Frames as the overlay draws them: only while the dock asks.
        let whole = std::cell::RefCell::new(Vec::new());
        let frames = |dock: &mut Dock, from: Instant, until: u64, costs: &mut Vec<f32>, shots: &[u64], tag: &str| {
            let mut next = 0;
            let mut last = Instant::now();
            while from.elapsed() < std::time::Duration::from_millis(until) {
                pump();
                if dock.moving() {
                    let now = Instant::now();
                    dock.step(now.duration_since(last).as_secs_f32().min(1.0 / 30.0));
                    last = now;
                    // What drawing it takes, and the whole frame with its hand-over.
                    let t = Instant::now();
                    let mut drawn = 0.0;
                    surface
                        .draw(|g| {
                            dock.draw(g, &mut |_, _| None);
                            drawn = t.elapsed().as_micros() as f32 / 1000.0;
                        })
                        .expect("a dock frame");
                    costs.push(drawn);
                    // Which frame: its phase, its number in it, and when (ms in).
                    whole.borrow_mut().push((t.elapsed().as_micros() as f32 / 1000.0, drawn, tag.to_string(), costs.len(), from.elapsed().as_millis()));
                }
                while next < shots.len() && from.elapsed() >= std::time::Duration::from_millis(shots[next]) {
                    // Let the compositor show the last frame first.
                    std::thread::sleep(std::time::Duration::from_millis(4));
                    let px = grab(bx, by, bw, bh);
                    nightsky_win::image::save_png(&dir.join(format!("dock-gear-{id}-{tag}-{:04}.png", shots[next])), &px, bw as u32, bh as u32).expect("the picture");
                    next += 1;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        let mut warm = Vec::new();
        frames(&mut dock, Instant::now(), 1200, &mut warm, &[1100], "rest");
        // The dock's first frames as it's shown: its first Present is the
        // window's swap chain made ready, not the gear (told apart below).
        let shown = whole.take();
        // At rest: no frame at all.
        let mut rest = Vec::new();
        frames(&mut dock, Instant::now(), 2000, &mut rest, &[], "rest");
        assert!(rest.is_empty(), "{id}: a dock at rest draws nothing: {} frames", rest.len());
        let shots: Vec<u64> = (0..=14).map(|i| i * 50).collect();
        let mut spin = Vec::new();
        let opened = Instant::now();
        dock.set_ours_open(true);
        dock.set_powered(Some(Instant::now()));
        frames(&mut dock, opened, 900, &mut spin, &shots, "open");
        let mut close = Vec::new();
        let closed = Instant::now();
        dock.set_ours_open(false);
        frames(&mut dock, closed, 600, &mut close, &[0, 50, 100, 150, 200, 400], "close");
        let mut tick = Vec::new();
        if idle {
            // An idle tooth: 12 s after the close, as at rest.
            frames(&mut dock, closed, 12_100, &mut Vec::new(), &[], "wait");
            let ticked = Instant::now();
            assert!(dock.drive.idle(ticked, || 0), "a tooth is due");
            frames(&mut dock, ticked, 500, &mut tick, &[0, 83, 166, 300], "tick");
        }
        let stats = |name: &str, v: &mut Vec<f32>| {
            v.sort_by(f32::total_cmp);
            let median = v.get(v.len() / 2).copied().unwrap_or(0.0);
            let worst = v.last().copied().unwrap_or(0.0);
            format!("{id} {name}: {} frames, drawing median {median:.2} ms, worst {worst:.2} ms", v.len())
        };
        report.push(stats("spin-up", &mut spin));
        report.push(stats("close", &mut close));
        if idle {
            report.push(stats("idle tooth", &mut tick));
        }
        let first = shown.first().map_or(0.0, |f| f.0);
        let after = shown.iter().skip(1).map(|f| f.0).fold(0.0, f32::max);
        report.push(format!("{id} as it's shown: its first frame with its hand-over {first:.2} ms (the swap chain's first Present), the {} after it worst {after:.2} ms", shown.len().saturating_sub(1)));
        let mut all = whole.take();
        all.sort_by(|a, z| a.0.total_cmp(&z.0));
        report.push(format!("{id} the gear's every frame with its hand-over (EndDraw, Present): {} frames, median {:.2} ms, worst {:.2} ms", all.len(), all.get(all.len() / 2).map_or(0.0, |f| f.0), all.last().map_or(0.0, |f| f.0)));
        // The slowest few, and where they fell: the drawing, the rest the hand-over.
        let slow: Vec<String> = all.iter().rev().take(4).map(|(ms, drawn, tag, n, at)| format!("{ms:.1} ms ({drawn:.1} drawing) in {tag} frame {n}, {at} ms in")).collect();
        report.push(format!("{id} slowest: {}", slow.join("; ")));
        surface.hide();
        super::super::surface::hide_window(backdrop);
    }
    // SAFETY: the test's own windows.
    unsafe {
        let _ = DestroyWindow(window);
        let _ = DestroyWindow(backdrop);
    }
    for line in &report {
        println!("{line}");
    }
}

/// Answer first, timed: from an open request to the dock's first changed frame on the screen, and to the gear's first turned
/// frame, warm (Start just closed) and cold (its graphics let go, as after two minutes shut), in the plain order (Start's open
/// work first, then the dock) and answering first (the dock's press drawn and handed over before Start's open). Times are on the
/// compositor's clock: the first frame it composed aimed after the dock's frame was handed over. A real Start on the main screen
/// and a real dock window of the test's own a little above the installed one. `cargo test -p nightsky-daemon --release -- --ignored
/// live_the_dock_answers_an_open_request_first --nocapture --test-threads=1`.
#[test]
#[ignore = "live: opens Start on the main screen 21 times (it takes the keyboard 18 times and gives it back) and shows a dock of its own no-activate"]
fn live_the_dock_answers_an_open_request_first() {
    use super::super::gfx::{composed, composed_after, counter_now};
    use super::super::start::{Ask, Leave, Start};
    use super::super::surface::Surface;
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, DispatchMessageW, GetForegroundWindow, MSG, PM_REMOVE, PeekMessageW, TranslateMessage};
    use windows::core::w;

    thread_local! {
        /// What took long in the turns after an open: slices of the loop, and messages.
        static SLOW: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    /// A dock frame handed over: when (counter s), the last frame
    /// composed before it, when it was composed once known, the gear's turn.
    struct Shown {
        at: f64,
        base: u64,
        composed: Option<f64>,
        turned: f32,
    }
    fn pump() {
        let mut msg = MSG::default();
        // SAFETY: the usual message pump, on this thread.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let t = counter_now();
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
                let ms = (counter_now() - t) * 1000.0;
                if ms >= 4.0 {
                    let mut class = [0u16; 64];
                    let n = windows::Win32::UI::WindowsAndMessaging::GetClassNameW(msg.hwnd, &mut class);
                    SLOW.with(|s| s.borrow_mut().push(format!("[msg 0x{:x} to {} {ms:.1} ms]", msg.message, String::from_utf16_lossy(&class[..n.max(0) as usize]))));
                }
            }
        }
    }
    /// A frame of the dock, as the overlay draws one.
    fn frame(dock: &mut Dock, surface: &Surface, dt: f32, shown: &mut Vec<Shown>) {
        dock.step(dt);
        let base = composed();
        let turned = dock.drive.frame(Instant::now()).turned;
        surface.draw(|g| dock.draw(g, &mut |_, _| None)).expect("a dock frame");
        shown.push(Shown { at: counter_now(), base, composed: None, turned });
    }
    /// The overlay's turns for `ms`: Start's turn, the dock told as
    /// `dock_turn` tells it, then the frame (the dock, then Start). The
    /// dock's frames are timed on the compositor's clock as they go.
    fn turns(dock: &mut Dock, surface: &Surface, start: &mut Start, ms: u64, shown: &mut Vec<Shown>) {
        SLOW.with(|s| s.borrow_mut().clear());
        let t0 = counter_now();
        let slice = |what: &str, from: f64| {
            let now = counter_now();
            let ms = (now - from) * 1000.0;
            if ms >= 6.0 && (from - t0) * 1000.0 < 250.0 {
                SLOW.with(|s| s.borrow_mut().push(format!("{what} {ms:.1} ms at {:.0}", (from - t0) * 1000.0)));
            }
        };
        let end = Instant::now() + std::time::Duration::from_millis(ms);
        let mut last = Instant::now();
        while Instant::now() < end {
            let t = counter_now();
            pump();
            slice("pump", t);
            let now = Instant::now();
            let t = counter_now();
            start.turn(now);
            slice("start.turn", t);
            let ours = start.is_open();
            dock.set_ours_open(ours);
            if ours {
                dock.set_powered(start.powered_at());
                dock.set_shaft(start.shaft());
            }
            let dt = now.duration_since(last).as_secs_f32().min(1.0 / 30.0);
            last = now;
            if dock.moving() {
                let t = counter_now();
                frame(dock, surface, dt, shown);
                slice("dock frame", t);
            }
            let t = counter_now();
            start.step(dt);
            slice("start.step", t);
            for s in shown.iter_mut().filter(|s| s.composed.is_none()) {
                s.composed = composed_after(s.base, s.at);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    // SAFETY: as nightskyd's main does, before any window.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let _queue = super::super::gfx::dispatcher_queue();
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    // SAFETY: plain queries.
    let users = unsafe { GetForegroundWindow() }.0 as isize;
    let screen = unsafe { MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
    let theme = Arc::new(nightsky_theme::by_id("graphite"));
    let place = super::super::place::dock_place(1.0);
    let window = super::super::windows::input_window(w!("NightSky-dock-answer-test"), Some(plain)).expect("a dock window");
    let mut surface = Surface::new("dock-answer", Some(window));
    surface.open(place.w, place.h, place.scale, Some(&theme));
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(super::super::tools::sample_apps()));
    dock.apply(DockShow::Status(Box::new(super::super::tools::sample_status())));
    surface.show_at(place.x, place.y - (180.0 * place.scale) as i32, place.w as i32, place.h as i32);
    let mut start = Start::new(theme.clone());
    let mut report = Vec::new();
    // Warm: Start just closed. Card ready: its graphics let go but the
    // graphics card kept (closed 2 to 6 minutes). Cold: both let go
    // (closed 6 minutes or more), the card made as it opens.
    const KINDS: [&str; 4] = ["warm", "card ready", "cold", "cold, keyboard left"];
    let mut rows: Vec<(usize, bool, f64, f64, f64, f64)> = Vec::new();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // The dock up and at rest before anything is asked.
        turns(&mut dock, &surface, &mut start, 1500, &mut Vec::new());
        for _ in 0..3 {
            for (kind, answer) in [(2, false), (2, true), (1, false), (1, true), (0, false), (0, true), (3, true)] {
                super::super::start::NO_KEYBOARD.with(|k| k.set(kind == 3));
                turns(&mut dock, &surface, &mut start, 900, &mut Vec::new());
                if kind > 0 {
                    start.lose();
                }
                if kind == 1 {
                    start.warm();
                    let t = Instant::now();
                    while !start.card_state().0 && t.elapsed() < std::time::Duration::from_secs(3) {
                        turns(&mut dock, &surface, &mut start, 50, &mut Vec::new());
                    }
                }
                turns(&mut dock, &surface, &mut start, 200, &mut Vec::new());
                let rest = dock.drive.frame(Instant::now()).turned;
                let mut shown = Vec::new();
                let card_before = start.card_state();
                let asked = counter_now();
                if answer {
                    dock.answer_start();
                    frame(&mut dock, &surface, 0.0, &mut shown);
                }
                start.open(screen, Ask { theme: &theme, calm: false, ui: 1.0, dock: None, close_after: std::time::Duration::from_secs(45), lively_on_battery: false });
                let opened = (counter_now() - asked) * 1000.0;
                let card_after = start.card_state();
                turns(&mut dock, &surface, &mut start, 600, &mut shown);
                let ms = |s: Option<&Shown>| s.and_then(|s| s.composed).map_or(f64::NAN, |c| (c - asked) * 1000.0);
                let first = ms(shown.first());
                let gear = ms(shown.iter().find(|s| (s.turned - rest).abs() > 1e-4));
                let start_first = start.first_frame.unwrap_or(f64::NAN);
                report.push(format!(
                    "{} {}: Start's open work {opened:.1} ms; dock's first changed frame composed {first:.1} ms; the gear's first turn composed {gear:.1} ms; Start's first composed frame {start_first:.1} ms",
                    KINDS[kind],
                    if answer { "answer first" } else { "as before R11" },
                ));
                rows.push((kind, answer, opened, first, gear, start_first));
                report.push(format!("    slow slices after the open (ms in): {}; card (there, being made, later) before {card_before:?}, after the open {card_after:?}, after the close {:?}", SLOW.with(|s| s.borrow().join("; ")), start.card_state()));
                start.close(Leave::Back);
                turns(&mut dock, &surface, &mut start, 400, &mut Vec::new());
            }
        }
    }));
    start.lose();
    surface.hide();
    // SAFETY: the test's own window.
    unsafe {
        let _ = DestroyWindow(window);
    }
    if users != 0 {
        nightsky_win::focus::bring_forward(users);
    }
    for line in &report {
        println!("{line}");
    }
    for (kind, name) in KINDS.iter().enumerate() {
        for answer in [false, true] {
            let pick: Vec<_> = rows.iter().filter(|r| r.0 == kind && r.1 == answer).collect();
            let list = |f: fn(&(usize, bool, f64, f64, f64, f64)) -> f64| pick.iter().map(|r| format!("{:.0}", f(r))).collect::<Vec<_>>().join(", ");
            println!(
                "SUMMARY {} {}: dock's first changed frame [{}] ms; gear's first turn [{}] ms; Start's open work [{}] ms; Start's first composed frame [{}] ms",
                name,
                if answer { "answer first" } else { "as before R11" },
                list(|r| r.3),
                list(|r| r.4),
                list(|r| r.2),
                list(|r| r.5)
            );
        }
    }
    if let Err(e) = outcome {
        std::panic::resume_unwind(e);
    }
    let worst = rows.iter().filter(|r| r.1).map(|r| r.3).fold(0.0, f64::max);
    assert!(rows.iter().filter(|r| r.1).all(|r| r.3.is_finite()), "every answer was composed");
    // The press is handed over before Start's open work; it shows on
    // the compositor's next frame (two at most, at 60 Hz).
    assert!(worst <= 34.0, "the press shows at once, whatever Start's open costs: worst {worst:.1} ms");
}

/// Answer first: asked to open Start, the dock's Start button is pressed in on
/// the very next frame it draws (sunk 2 DIPs on whole pixels and 12% darker:
/// the frame differs where the button is), before anything of Start's. It stays
/// down until Start's power-on begins, then comes back up as a Detent and
/// stands; never powered on (refused, or a close), it's up by 500 ms all the
/// same.
#[test]
fn the_start_button_answers_a_request_on_the_next_frame() {
    use super::super::gfx::Offscreen;
    use super::super::mass::{Class, Move, PRESS_SINK, on_pixels};
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let scale = 1.25;
    let (w, h) = (1600u32, ((HEAD + 72.0) * scale) as u32);
    let mut off = Offscreen::new(w, h, scale).unwrap();
    off.set_theme(Arc::new(nightsky_theme::by_id("graphite")));
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    let before = off.render(|g| dock.draw(g, &mut |_, _| None)).unwrap();
    assert!(!dock.moving(), "at rest, nothing to draw");
    dock.answer_start();
    assert!(dock.moving(), "a frame is asked for at once");
    let asked = Instant::now();
    assert_eq!(dock.start_pressed(asked), 1.0, "pressed in");
    let after = off.render(|g| dock.draw(g, &mut |_, _| None)).unwrap();
    // Only the Start button changed, and it did.
    let cx = (dock.at_rest(w as f32 / scale).0.iter().find(|c| c.part == Part::Start).unwrap().cx * scale) as usize;
    let changed: Vec<usize> = (0..(w * h) as usize).filter(|&i| before[i * 4..i * 4 + 3] != after[i * 4..i * 4 + 3]).map(|i| i % w as usize).collect();
    assert!(!changed.is_empty(), "the next frame shows the press");
    assert!(changed.iter().all(|&x| x.abs_diff(cx) <= (30.0 * scale) as usize), "and only on the Start button: {cx}, {:?}", (changed.iter().min(), changed.iter().max()));
    for s in [1.0, 1.25, 1.5] {
        let px = on_pixels(PRESS_SINK, s) * s;
        assert!((px - px.round()).abs() < 1e-4 && px >= 2.0, "sunk on whole pixels at {s}: {px}");
    }
    // Start's first composed frame 30 ms after: down till then, then back
    // up as a Detent, a little past rest and at rest by its end.
    let powered = asked + std::time::Duration::from_millis(30);
    dock.set_ours_open(true);
    dock.set_powered(Some(powered));
    let ms = |m: f32| super::super::drive::after(powered, m);
    let back = Move::new(Class::Detent).ms;
    assert_eq!(dock.start_pressed(powered - std::time::Duration::from_millis(1)), 1.0, "down until the power-on begins");
    assert!(dock.start_pressed(ms(back * 0.3)) < 1.0, "coming back up");
    assert!(dock.start_pressed(ms(back * 0.7)) < 0.0, "a little past rest, as a Detent");
    assert_eq!(dock.start_pressed(ms(back)), 0.0, "at rest by its end");
    assert!(!dock.start_press_moving(ms(back + 1.0)), "and asks for nothing more");
    // Never powered on: up by 500 ms all the same.
    let mut lone = Dock::new();
    lone.answer_start();
    let t = Instant::now() + std::time::Duration::from_millis(500) + std::time::Duration::from_secs_f32(back / 1000.0 + 0.002);
    assert_eq!(lone.start_pressed(t), 0.0, "up by 500 ms, refused or not");
}

/// In Calm the gear stands still: no tooth under the pointer, on a press, at
/// rest or as Start opens and closes; Start's clicks still step it at once, and
/// its lamp is simply lit while Start is open.
#[test]
fn in_calm_the_start_gear_stands_still() {
    motion::set_feel(nightsky_theme::Motion::Snap, true);
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    dock.set_pointer(Some((centre(&dock, Part::Start), ON_BAR)), 1600.0);
    dock.press_with(1600.0, VH, (centre(&dock, Part::Start), ON_BAR), Button::Left, Mods::default());
    dock.set_ours_open(true);
    dock.set_powered(Some(Instant::now()));
    let now = Instant::now();
    assert_eq!(dock.drive.landing(), 0.0, "still");
    assert_eq!(dock.drive.frame(now).lamp, super::super::drive::LAMP_OPEN, "the lamp lit at once while open, strongly");
    assert!(!dock.drive.idle(now + std::time::Duration::from_secs(60), || 0), "no tooth at rest");
    dock.set_shaft(0);
    dock.set_shaft(1);
    assert_eq!(dock.drive.frame(Instant::now()).turned, 1.0, "a click steps it at once");
    dock.set_ours_open(false);
    assert_eq!(dock.drive.landing(), 1.0);
    assert_eq!(dock.drive.frame(Instant::now()).lamp, 0.0, "and goes out");
    motion::set_feel(nightsky_theme::Motion::Snap, false);
}

/// Project Night Sky's Start stands on the bar, over the room its labels take: no
/// label shows while it's open, even with the pointer on a part, and the
/// pointer's name comes back once it closes.
#[test]
fn no_label_draws_over_nightskys_start_while_it_stands_on_the_bar() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    dock.set_pointer(Some((centre(&dock, Part::Start), ON_BAR)), 1600.0);
    dock.set_ours_open(true);
    dock.set_powered(Some(Instant::now()));
    dock.hush(false);
    settle(&mut dock);
    assert!(dock.label.value < 0.01, "no label over the sheet: {}", dock.label.value);
    assert!(dock.light_of(Part::Start) > 0.99, "Start stays lit while it's open");
    dock.set_ours_open(false);
    dock.hush(false);
    settle(&mut dock);
    assert!(dock.label.value > 0.99, "the pointer on Start names it again");
    dock.set_pointer(None, 1600.0);
    dock.hush(false);
    settle(&mut dock);
    assert!(dock.label.value < 0.01 && dock.light_of(Part::Start) < 0.01, "and with the pointer gone, nothing is left");
}

#[test]
fn start_is_lit_while_either_start_is_open_and_only_then() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    // (Windows' open, ours open) → lit
    for (windows, ours, lit) in [(false, false, false), (true, false, true), (false, true, true), (true, true, true), (false, false, false)] {
        dock.set_start_open(windows);
        dock.set_ours_open(ours);
        dock.set_powered(Some(Instant::now()));
        settle(&mut dock);
        assert_eq!(dock.light_of(Part::Start) > 0.99, lit, "Windows' {windows}, ours {ours}");
        assert_eq!(dock.light_of(Part::Start) < 0.01, !lit, "Windows' {windows}, ours {ours}");
    }
}

#[test]
fn a_click_on_start_asks_the_app_and_a_right_click_is_still_win_x() {
    for slim in [false, true] {
        let mut dock = Dock::new();
        if slim {
            dock.set_slim();
        }
        dock.apply(DockShow::Items(vec![app("a")]));
        settle(&mut dock);
        let at = (centre(&dock, Part::Start), ON_BAR);
        assert_eq!(dock.press(1600.0, VH, at, Button::Left), Some(Press::Command(DockCommand::Start { screen: None, dial: false })), "slim {slim}");
        assert_eq!(dock.press(1600.0, VH, at, Button::Right), Some(Press::Command(DockCommand::Keys(&[WIN, 0x58]))), "slim {slim}");
        // The dial's press on Start says so: it needs the key step a click doesn't.
        dock.nav_start();
        assert_eq!(dock.dial_part(1600.0), Some(Part::Start));
        assert_eq!(dock.nav_click(1600.0), Some(Press::Command(DockCommand::Start { screen: None, dial: true })), "slim {slim}");
        assert_eq!(dock.nav_menu(1600.0), Some(Press::Command(DockCommand::Keys(&[WIN, 0x58]))), "slim {slim}");
    }
}

#[test]
fn the_bar_stays_up_while_nightskys_start_is_open_on_it() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    dock.apply(DockShow::Hidden(Cover::Maximized));
    settle(&mut dock);
    assert!(dock.reveal.value < 0.02, "a maximised window has the screen");
    dock.set_ours_open(true);
    dock.set_powered(Some(Instant::now()));
    assert!(dock.moving(), "it comes back at once");
    settle(&mut dock);
    assert!(dock.reveal.value > 0.98, "Start stands on it");
    // A window maximised while Start is open doesn't take it away.
    dock.apply(DockShow::Hidden(Cover::Open));
    dock.apply(DockShow::Hidden(Cover::Maximized));
    settle(&mut dock);
    assert!(dock.reveal.value > 0.98);
    dock.set_ours_open(false);
    settle(&mut dock);
    assert!(dock.reveal.value < 0.02, "it slides away again after");
    // A borderless full-screen window: the window comes back up with Start.
    dock.apply(DockShow::Hidden(Cover::FullScreen));
    settle(&mut dock);
    assert!(dock.off_screen());
    dock.set_ours_open(true);
    dock.set_powered(Some(Instant::now()));
    assert!(!dock.off_screen());
    settle(&mut dock);
    assert!(dock.reveal.value > 0.98);
    dock.set_ours_open(false);
    settle(&mut dock);
    assert!(dock.off_screen());
    // Never over a game that has the screen.
    dock.apply(DockShow::Game(true));
    dock.set_ours_open(true);
    dock.set_powered(Some(Instant::now()));
    settle(&mut dock);
    assert!(dock.off_screen());
}

/// Held down, a part is a Press: in at once and for as long as it's held; let
/// go, back up as a Detent (a little past rest, then at rest by 120 ms), and
/// nothing more. The dial's click, never held, is a Press too: down a frame,
/// then up. Calm: up at once on letting go.
#[test]
fn a_held_part_is_pressed_in_and_comes_back_as_a_detent() {
    use super::super::mass::{Class, Move};
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    let at = (centre(&dock, Part::App(0)), ON_BAR);
    dock.set_pointer(Some(at), 1600.0);
    dock.set_held(Some(at), 1600.0);
    let down = Instant::now();
    assert_eq!(dock.pressed_in(Part::App(0), down), 1.0, "in on the next frame");
    assert!(dock.moving(), "a frame is asked for");
    let later = down + std::time::Duration::from_secs(3);
    assert_eq!(dock.pressed_in(Part::App(0), later), 1.0, "in while it's held");
    assert_eq!(dock.pressed_in(Part::App(1), later), 0.0, "and only it");
    dock.set_held(None, 1600.0);
    let up = Instant::now().max(down + START_HELD_LEAST);
    let back = Move::new(Class::Detent).ms;
    let ms = |m: f32| super::super::drive::after(up, m);
    assert!(dock.pressed_in(Part::App(0), ms(back * 0.3)) > 0.0 && dock.pressed_in(Part::App(0), ms(back * 0.3)) < 1.0, "on its way up");
    assert!(dock.pressed_in(Part::App(0), ms(back * 0.7)) < 0.0, "a little past rest, as a Detent");
    assert_eq!(dock.pressed_in(Part::App(0), ms(back)), 0.0, "at rest by its time");
    assert!(!dock.key_moving(ms(back + 1.0)), "and asks for nothing more");
    // The dial's click: down a frame, then up.
    let mut dial = Dock::new();
    dial.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dial);
    dial.tap(Part::App(0));
    let now = Instant::now();
    assert_eq!(dial.pressed_in(Part::App(0), now), 1.0);
    assert_eq!(dial.pressed_in(Part::App(0), super::super::drive::after(now + START_HELD_LEAST, back)), 0.0, "up by a frame and a Detent");
    // Calm: up at once.
    motion::set_feel(nightsky_theme::Motion::Snap, true);
    let mut calm = Dock::new();
    calm.apply(DockShow::Items(vec![app("a")]));
    calm.tap(Part::App(0));
    assert_eq!(calm.pressed_in(Part::App(0), Instant::now() + START_HELD_LEAST), 0.0, "Calm: no Detent back");
    motion::set_feel(nightsky_theme::Motion::Snap, false);
}

#[test]
fn a_dragged_pin_rides_on_the_pointer_and_the_others_step_aside() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![pin("a"), pin("b"), pin("c")]));
    settle(&mut dock);
    let (a, c) = (centre(&dock, Part::App(0)), centre(&dock, Part::App(2)));
    dock.set_pointer(Some((a, ON_BAR)), 1600.0);
    dock.set_held(Some((a, ON_BAR)), 1600.0);
    dock.set_pointer(Some((c, ON_BAR)), 1600.0);
    assert!((dock.slots[0].shift.value - (c - a)).abs() < 0.5, "on the pointer");
    let w = dock.at_rest(1600.0).0.iter().find(|x| x.part == Part::App(1)).unwrap().w;
    assert_eq!(dock.slots[1].shift.target, -w);
    assert_eq!(dock.slots[2].shift.target, -w);
    assert!(dock.rested(1600.0).is_none(), "no preview while it's dragged");
    dock.set_held(None, 1600.0);
    assert!(dock.settling.is_some(), "it waits there for the new order");
    // The new order comes, and nothing jumps.
    dock.last_vw = 1600.0;
    dock.apply(DockShow::Items(vec![pin("b"), pin("c"), pin("a")]));
    assert!(dock.settling.is_none());
    settle(&mut dock);
    assert_eq!(keys(&dock), ["b", "c", "a"]);
}

/// Opening an app hops as a gravity bounce: up and down in `HOP_UP_MS`, a pixel
/// shorter as it lands for 33 ms, then a second hop half as long and a quarter
/// as high, a last landing, and it stands: not hopping for up to 8 s as before.
/// Its window showing mid-hop never cuts it off in the air. In each feel's
/// time; Calm doesn't hop.
#[test]
fn opening_an_app_bounces_twice_and_stands() {
    use super::super::mass::IMPACT_MS;
    use nightsky_theme::Motion;
    motion::set_feel(Motion::Snap, false);
    let mut dock = Dock::new();
    let mut closed = pin("a");
    closed.windows.clear();
    dock.apply(DockShow::Items(vec![closed]));
    settle(&mut dock);
    let at = (centre(&dock, Part::App(0)), ON_BAR);
    dock.press(1600.0, VH, at, Button::Left);
    assert!(dock.slots[0].hopping().is_some());
    assert!(dock.moving());
    dock.apply(DockShow::Items(vec![pin("a")]));
    assert!(dock.slots[0].hop.is_some(), "its window showing doesn't stop it in the air");
    let hop = Hop::now();
    let (up, second) = (HOP_UP_MS, HOP_UP_MS + IMPACT_MS);
    assert_eq!(hop.ms(), HOP_UP_MS * (1.0 + HOP_KEEP) + 2.0 * IMPACT_MS);
    let seen: Vec<(f32, bool)> = (0..=hop.ms() as u32 + 20).map(|m| hop.at(m as f32)).collect();
    let peak = |from: f32, to: f32| seen[from as usize..to as usize].iter().map(|s| s.0).fold(0.0, f32::max);
    assert!((peak(0.0, up) - HOP).abs() < 0.01, "the first hop {HOP} DIPs high");
    assert!((peak(second, second + up * HOP_KEEP) - HOP * HOP_KEEP * HOP_KEEP).abs() < 0.01, "the second a quarter as high");
    let landing: Vec<usize> = seen.iter().enumerate().filter(|(_, s)| s.1).map(|(m, _)| m).collect();
    assert_eq!(landing.len(), 2 * IMPACT_MS as usize, "two landings of 33 ms");
    assert!(landing.iter().all(|&m| seen[m].0 == 0.0), "squashed only on the ground");
    assert!(seen[hop.ms() as usize..].iter().all(|&s| s == (0.0, false)), "then it stands");
    assert!(seen.iter().all(|s| s.0 <= HOP), "never higher than its first hop");
    // In each feel's time; done once its time is up.
    motion::set_feel(Motion::Heavy, false);
    assert!(Hop::now().ms() > hop.ms(), "slower in Heavy");
    motion::set_feel(Motion::Snap, false);
    dock.slots[0].hop = Some(Instant::now() - std::time::Duration::from_millis(hop.ms() as u64 + 1));
    assert!(dock.slots[0].hopping().is_none(), "done by {} ms", hop.ms());
    // Calm: no hop.
    motion::set_feel(Motion::Snap, true);
    dock.slots[0].hop = Some(Instant::now());
    assert!(dock.slots[0].hopping().is_none());
    motion::set_feel(Motion::Snap, false);
}

/// Apps come, go and move along the bar as Medium bodies: on their way at once,
/// there on the class's time and not a frame later, with nothing after. A
/// spring would have no end time.
#[test]
fn apps_arrive_leave_and_move_as_medium_bodies_on_time() {
    use super::super::mass::Move;
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let medium = Move::new(Class::Medium).ms;
    let step = |dock: &mut Dock, ms: f32| dock.step(ms / 1000.0);
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![pin("a"), pin("b")]));
    settle(&mut dock);
    dock.last_vw = 1600.0;
    // Arriving.
    dock.apply(DockShow::Items(vec![pin("a"), pin("c"), pin("b")]));
    let c = dock.slots.iter().position(|s| s.item.key == "c").unwrap();
    step(&mut dock, medium * 0.5);
    let half = dock.slots[c].presence.value;
    assert!(half > 0.5 && half < 1.0, "on its way, decelerating: {half}");
    step(&mut dock, medium * 0.5 + 0.01);
    assert_eq!(dock.slots[c].presence.value, 1.0, "there on its time");
    assert!(dock.slots.iter().all(Slot::settled), "and nothing after");
    // Leaving: gone on its time.
    dock.apply(DockShow::Items(vec![pin("a"), pin("b")]));
    step(&mut dock, medium * 0.5);
    assert_eq!(dock.slots.len(), 3, "still going");
    step(&mut dock, medium * 0.5 + 0.01);
    assert_eq!(keys(&dock), ["a", "b"], "gone on its time");
    // Moving: from where it was drawn, home on its time.
    settle(&mut dock);
    dock.apply(DockShow::Items(vec![pin("b"), pin("a")]));
    assert_eq!(keys(&dock), ["b", "a"]);
    let (b, a) = (dock.slots[0].shift.value, dock.slots[1].shift.value);
    assert!(b > 10.0 && a < -10.0, "each starts where it was drawn: {b} {a}");
    step(&mut dock, medium * 0.5);
    assert!(dock.slots[0].shift.value.abs() < b.abs() && dock.slots[0].shift.value > 0.0, "on its way: {}", dock.slots[0].shift.value);
    step(&mut dock, medium * 0.5 + 0.01);
    assert!(dock.slots.iter().all(|s| s.shift.value == 0.0 && s.settled()), "home on its time");
}

/// The swell's track follows the pointer as Light: on its way at once, there on
/// the class's time, nothing after. What comes onto an icon under the pointer
/// (its scan, Light; its brackets, a Detent) asks for frames only as long as
/// the longer of them, in every feel: no 360 ms scan, nothing on twos.
#[test]
fn the_track_follows_as_light_and_the_hover_asks_for_its_time_only() {
    use super::super::mass::Move;
    use nightsky_theme::Motion;
    for motion in [Motion::Snap, Motion::Heavy, Motion::Glide, Motion::Quick] {
        motion::set_feel(motion, false);
        let (light, detent) = (Move::new(Class::Light), Move::new(Class::Detent));
        assert_eq!(hover_ms(), light.ms.max(detent.ms), "{motion:?}");
        let mut dock = Dock::new();
        dock.apply(DockShow::Items(vec![pin("a"), pin("b"), pin("c")]));
        settle(&mut dock);
        dock.set_pointer(Some((500.0, 10.0)), 1600.0);
        settle(&mut dock);
        assert_eq!(dock.x.value, 500.0);
        dock.set_pointer(Some((700.0, 10.0)), 1600.0);
        dock.step(light.ms / 2000.0);
        let half = dock.x.value;
        assert!((half - (500.0 + 200.0 * light.at(light.ms / 2.0))).abs() < 0.1, "{motion:?}: a Light move: {half}");
        dock.step(light.ms / 2000.0 + 0.00001);
        assert!(dock.x.value == 700.0 && dock.x.settled(), "{motion:?}: there on its time");
    }
    motion::set_feel(Motion::Snap, false);
}

/// An app asking for attention flashes as light does: each beat lit at once and
/// decaying to nothing within 120 ms, a beat every `FLASH_MS`, then it holds.
#[test]
fn the_attention_flash_is_lit_at_once_and_decays_as_light() {
    use super::super::mass::{LIGHT_CUT_MS, light};
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let beat = |ms: f32| light(ms % motion::feel().real(FLASH_MS));
    assert_eq!(beat(0.0), 1.0, "lit at once");
    assert!(beat(40.0) < 0.4 && beat(40.0) > 0.3, "decaying, τ 40 ms: {}", beat(40.0));
    assert_eq!(beat(LIGHT_CUT_MS), 0.0, "out by 120 ms");
    assert!((LIGHT_CUT_MS as u32..FLASH_MS as u32).all(|m| beat(m as f32) == 0.0), "dark until the next beat");
    assert_eq!(beat(FLASH_MS), 1.0, "the next beat");
}

/// Slid away under a maximized window, the bar comes up as a window flies into
/// it, stays up for its landing and a moment after, and goes again; the hit
/// holds it that moment longer.
#[test]
fn the_bar_comes_up_for_a_window_flying_in_and_goes_after() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    dock.apply(DockShow::Hidden(Cover::Maximized));
    settle(&mut dock);
    assert!(dock.away());
    dock.apply(DockShow::Lift(0, std::time::Duration::from_millis(360)));
    assert!(dock.moving(), "it comes up");
    settle(&mut dock);
    assert!(!dock.away() && dock.reveal.value > 0.99, "up for the landing");
    // Landed: up a moment more.
    dock.apply(DockShow::Hit("a".into(), 0));
    let until = dock.lifted.unwrap();
    assert!(until > Instant::now() + LINGER - std::time::Duration::from_millis(50));
    // That moment over, it goes, and nothing runs once it's away.
    dock.lifted = Some(Instant::now());
    settle(&mut dock);
    assert!(dock.away() && dock.lifted.is_none());
    dock.dirty = false;
    assert!(!dock.moving());
    // Over a game, nothing lifts it.
    dock.apply(DockShow::Game(true));
    dock.apply(DockShow::Lift(0, std::time::Duration::from_millis(360)));
    settle(&mut dock);
    assert!(dock.away());
}

/// A window flies into exactly where its icon is drawn: the real dock drawn off
/// screen on a 2560 x 1600 screen at 125%, each app's made-up icon found by its
/// colour, against the rect a flight lands on. Slid away (a maximized window in
/// front), it lands where the icon stands once the dock is back.
#[test]
fn a_window_lands_on_its_icon_as_it_is_drawn() {
    use super::super::fly::docks;
    use super::super::gfx::Offscreen;
    use super::super::place::Place;
    let scale = 1.25f32;
    let (pw, ph) = (2560u32, (VH * scale) as u32);
    let place = Place { x: 0, y: 1600 - ph as i32, w: pw, h: ph, scale, top: 0, centre: 1280, tall: 1600.0 / scale };
    // Solid icons: red, green and blue, so each is found by its colour.
    const COLOURS: [(&str, [u8; 3]); 3] = [("a", [0, 0, 255]), ("b", [0, 255, 0]), ("c", [255, 0, 0])];
    let art = |key: &str| DockItem { icon: key.into(), windows: vec![(100 + key.len() as isize, "A window".into())], ..pin(key) };
    let t = Arc::new(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0);
    let mut off = Offscreen::new(pw, ph, scale).unwrap();
    off.set_theme(t.clone());
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![art("a"), art("b"), art("c")]));
    settle(&mut dock);
    let px = off
        .render(|g| {
            dock.draw(g, &mut |g, key| {
                let bgr = COLOURS.iter().find(|(k, _)| *k == key)?.1;
                let px: Vec<u8> = (0..48 * 48).flat_map(|_| [bgr[0], bgr[1], bgr[2], 255]).collect();
                g.bitmap(&px, 48, 48).map(|b| (b, 48, 48, 1.0))
            })
        })
        .unwrap();
    let landing = docks::dock_of(&dock, t.island_form, &place).unwrap();
    // A window with no icon: a small square in the middle of the bar.
    let bar = dock.bar_at_rest(t.island_form, pw as f32 / scale, ph as f32 / scale);
    let middle = ((bar.left + bar.right) / 2.0 * scale, (bar.top + bar.bottom) / 2.0 * scale + place.y as f32);
    let m = landing.middle;
    println!("no icon: the bar's middle at {middle:?}, lands on ({}, {}, {}, {})", m.left, m.top, m.right, m.bottom);
    assert!((((m.left + m.right) as f32 / 2.0) - middle.0).abs() <= 1.0 && (((m.top + m.bottom) as f32 / 2.0) - middle.1).abs() <= 1.0);
    let landing = landing.icons;
    for (key, bgr) in COLOURS {
        // The drawn icon: every pixel of its colour, on screen.
        let mut found: Option<(i32, i32, i32, i32)> = None;
        for y in 0..ph {
            for x in 0..pw {
                let at = ((y * pw + x) * 4) as usize;
                let ours = (0..3).all(|c| if bgr[c] == 255 { px[at + c] > 200 } else { px[at + c] < 60 });
                if ours {
                    let (x, y) = (x as i32, y as i32 + place.y);
                    found = Some(found.map_or((x, y, x + 1, y + 1), |f| (f.0.min(x), f.1.min(y), f.2.max(x + 1), f.3.max(y + 1))));
                }
            }
        }
        let drawn = found.unwrap_or_else(|| panic!("{key}: its icon is drawn"));
        let to = landing.iter().find(|i| i.key == key).unwrap().at;
        let off_by = [to.left - drawn.0, to.top - drawn.1, to.right - drawn.2, to.bottom - drawn.3];
        println!("{key}: drawn {drawn:?}, lands on ({}, {}, {}, {}), off by {off_by:?} px", to.left, to.top, to.right, to.bottom);
        assert!(off_by.iter().all(|d| d.abs() <= 1), "{key}: within a pixel of the drawn icon");
    }
    // Slid away, the landing stays where the icons stand once it's back.
    dock.apply(DockShow::Hidden(Cover::Maximized));
    settle(&mut dock);
    assert!(dock.away());
    assert_eq!(docks::dock_of(&dock, t.island_form, &place).unwrap().icons, landing);
}

/// Strips of the dock's motion, written to `NIGHTSKY_PREVIEW_DIR` when it's set,
/// at 125%, a frame every 8 ms, in Graphite and Washi: the bar rising and
/// falling (Heavy), an app arriving and leaving, the apps reordering (Medium),
/// the pointer's swell, a press, the attention flash, and the opening hop at 3x
/// (`dock-{theme}-{what}-every8ms.png`).
#[test]
fn m2_dock_strips() {
    use super::super::gfx::Offscreen;
    use super::super::mass::Move;
    use super::super::strips::{self, Frame, Mark};
    let Some(dir) = strips::dir() else { return };
    let art = |key: &str| DockItem { icon: key.into(), ..pin(key) };
    let scale = 1.25f32;
    let (vw, vh) = (640.0f32, VH);
    let (pw, ph) = ((vw * scale) as u32, (vh * scale) as u32);
    // Made-up app pictures filling their box, so a pixel of squash shows:
    // a rounded square in a colour of its own, lighter at the top.
    fn shot(dock: &mut Dock, off: &mut Offscreen) -> Vec<u8> {
        off.render(|g| {
            dock.draw(g, &mut |g, key| {
                let (bgr, n) = match key {
                    "a" => ([0xD0u8, 0x90, 0x30], 48u32),
                    "b" => ([0x40, 0xA0, 0xE0], 48),
                    _ => ([0x70, 0xC0, 0x50], 48),
                };
                let mut px = Vec::with_capacity((n * n * 4) as usize);
                for y in 0..n {
                    for x in 0..n {
                        let (dx, dy) = ((x as f32 + 0.5 - n as f32 / 2.0).abs() - (n as f32 / 2.0 - 10.0), (y as f32 + 0.5 - n as f32 / 2.0).abs() - (n as f32 / 2.0 - 10.0));
                        let inside = (dx.max(0.0).hypot(dy.max(0.0)) <= 10.0) as u32;
                        let lift = if y < 3 { 70 } else { 30 * (n - y) / n };
                        for c in bgr {
                            px.push(((u32::from(c) + lift).min(255) * inside) as u8);
                        }
                        px.push((255 * inside) as u8);
                    }
                }
                g.bitmap(&px, n, n).map(|b| (b, n, n, 1.0))
            })
        })
        .unwrap()
    }
    // The pixels round `parts` (DIPs either side), from `top` DIPs to the bottom.
    let round = |dock: &Dock, parts: &[Part], side: f32, top: f32| {
        let cells = dock.at_rest(vw).0;
        let of: Vec<&Cell> = cells.iter().filter(|c| parts.contains(&c.part)).collect();
        let l = of.iter().map(|c| c.cx - c.w / 2.0).fold(f32::MAX, f32::min) - side;
        let r = of.iter().map(|c| c.cx + c.w / 2.0).fold(f32::MIN, f32::max) + side;
        let (x, y) = ((l * scale).max(0.0) as u32, (top * scale) as u32);
        (x, y, ((r * scale) as u32).min(pw) - x, ph - y)
    };
    let medium = Move::new(Class::Medium).ms;
    let heavy = Move::new(Class::HeavyOpen);
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light)] {
        let t = Arc::new(nightsky_theme::resolve_for(id, &[], mode).0);
        let back = strips::backdrop(mode == nightsky_theme::Mode::Light);
        let mut off = Offscreen::new(pw, ph, scale).unwrap();
        off.set_theme(t.clone());
        let three = || vec![art("a"), art("b"), art("c")];
        let fresh = |off: &mut Offscreen| {
            let mut dock = Dock::new();
            dock.apply(DockShow::Items(three()));
            settle(&mut dock);
            shot(&mut dock, off);
            dock
        };
        // Frames every 8 ms, stepping the dock between them; `at` sets
        // what runs on real time for frame `ms`.
        let run = |dock: &mut Dock, off: &mut Offscreen, last: u32, area: (u32, u32, u32, u32), mark: &dyn Fn(f32) -> Mark, at: &mut dyn FnMut(&mut Dock, f32)| {
            let mut frames = Vec::new();
            for ms in strips::times(last) {
                if ms > 0.0 {
                    dock.step(strips::EVERY as f32 / 1000.0);
                }
                at(dock, ms);
                frames.push(Frame { pixels: strips::crop(&shot(dock, off), pw, area), ms, mark: mark(ms) });
            }
            frames
        };
        let bar_marks = |ms: f32| if ms >= heavy.still_ms() { Mark::Still } else if ms >= heavy.ms { Mark::Landing } else { Mark::Moving };
        // The bar rising and falling.
        let mut dock = fresh(&mut off);
        let all: Vec<Part> = dock.at_rest(vw).0.iter().map(|c| c.part).collect();
        let whole = round(&dock, &all, 16.0, vh - BAR - 24.0);
        dock.apply(DockShow::Hidden(Cover::Maximized));
        settle(&mut dock);
        dock.apply(DockShow::Hidden(Cover::Open));
        let frames = run(&mut dock, &mut off, 304, whole, &bar_marks, &mut |_, _| {});
        strips::save(&dir, &format!("dock-{id}-rise-every8ms.png"), &frames, (whole.2, whole.3), 4, 304.0, 2, back);
        dock.apply(DockShow::Hidden(Cover::Maximized));
        let close = Move::new(Class::HeavyClose).ms;
        let frames = run(&mut dock, &mut off, 160, whole, &|ms| if ms >= close { Mark::Still } else { Mark::Moving }, &mut |_, _| {});
        strips::save(&dir, &format!("dock-{id}-fall-every8ms.png"), &frames, (whole.2, whole.3), 4, 160.0, 2, back);
        // An app arriving between two, then leaving.
        let mut dock = Dock::new();
        dock.apply(DockShow::Items(vec![art("a"), art("b")]));
        settle(&mut dock);
        shot(&mut dock, &mut off);
        dock.apply(DockShow::Items(vec![art("a"), art("c"), art("b")]));
        let area = round(&dock, &[Part::Start, Part::App(0), Part::App(1), Part::App(2)], 24.0, vh - BAR - 20.0);
        let still = |ms: f32| if ms >= medium { Mark::Still } else { Mark::Moving };
        let frames = run(&mut dock, &mut off, 200, area, &still, &mut |_, _| {});
        strips::save(&dir, &format!("dock-{id}-arrive-every8ms.png"), &frames, (area.2, area.3), 6, 200.0, 2, back);
        dock.apply(DockShow::Items(vec![art("a"), art("b")]));
        let frames = run(&mut dock, &mut off, 200, area, &still, &mut |_, _| {});
        strips::save(&dir, &format!("dock-{id}-leave-every8ms.png"), &frames, (area.2, area.3), 6, 200.0, 2, back);
        // Reordered: the first goes last, the others make way.
        let mut dock = fresh(&mut off);
        dock.apply(DockShow::Items(vec![art("b"), art("c"), art("a")]));
        let frames = run(&mut dock, &mut off, 200, area, &still, &mut |_, _| {});
        strips::save(&dir, &format!("dock-{id}-reorder-every8ms.png"), &frames, (area.2, area.3), 6, 200.0, 2, back);
        // The pointer coming onto the middle app: the swell, the label.
        let mut dock = fresh(&mut off);
        let b = dock.at_rest(vw).0.iter().find(|c| c.part == Part::App(1)).unwrap().cx;
        dock.set_pointer(Some((b, vh - 20.0)), vw);
        let light = Move::new(Class::Light).ms;
        let area = round(&dock, &[Part::Start, Part::App(0), Part::App(1), Part::App(2)], 40.0, 0.0);
        let frames = run(&mut dock, &mut off, 160, area, &|ms| if ms >= light.max(medium) { Mark::Still } else { Mark::Moving }, &mut |_, _| {});
        strips::save(&dir, &format!("dock-{id}-swell-every8ms.png"), &frames, (area.2, area.3), 6, 160.0, 2, back);
        // A press on an app, held 64 ms, at 3x: sunk 2 DIPs and darker,
        // the plate's light, then back up as a Detent.
        let mut dock = fresh(&mut off);
        let area = round(&dock, &[Part::App(0)], 6.0, vh - BAR - 14.0);
        let up = Move::new(Class::Detent).ms;
        let frames = run(&mut dock, &mut off, 200, area, &|ms| if ms >= 64.0 + up { Mark::Still } else { Mark::Moving }, &mut |dock, ms| {
            let down = Instant::now() - std::time::Duration::from_secs_f32(ms / 1000.0);
            dock.key = Some((Part::App(0), down, Some(down + std::time::Duration::from_millis(64))));
            dock.pressed = Some((Part::App(0), down));
        });
        strips::save(&dir, &format!("dock-{id}-press-every8ms-x3.png"), &frames, (area.2, area.3), 9, 200.0, 3, back);
        // The attention flash: two beats.
        let mut flashing = art("a");
        flashing.flashing = true;
        let mut dock = Dock::new();
        dock.apply(DockShow::Items(vec![flashing, art("b"), art("c")]));
        settle(&mut dock);
        shot(&mut dock, &mut off);
        let area = round(&dock, &[Part::App(0)], 6.0, vh - BAR - 14.0);
        let frames = run(&mut dock, &mut off, 160, area, &|ms| if ms >= super::super::mass::LIGHT_CUT_MS { Mark::Still } else { Mark::Moving }, &mut |dock, ms| {
            dock.slots[0].flash_since = Some(Instant::now() - std::time::Duration::from_secs_f32(ms / 1000.0));
        });
        strips::save(&dir, &format!("dock-{id}-attention-every8ms-x3.png"), &frames, (area.2, area.3), 9, 160.0, 3, back);
        // The opening hop at 3x: two hops, a device pixel shorter as it
        // lands (red), then it stands (green).
        let mut dock = fresh(&mut off);
        let area = round(&dock, &[Part::App(0)], 4.0, vh - BAR - 22.0);
        let hop = Hop::now();
        let last = hop.ms() as u32 + 24;
        let frames = run(&mut dock, &mut off, last, area, &|ms| if ms >= hop.ms() { Mark::Still } else if hop.at(ms).1 { Mark::Landing } else { Mark::Moving }, &mut |dock, ms| {
            dock.slots[0].hop = Some(Instant::now() - std::time::Duration::from_secs_f32(ms / 1000.0));
        });
        strips::save(&dir, &format!("dock-{id}-hop-every8ms-x3.png"), &frames, (area.2, area.3), 10, last as f32, 3, back);
    }
}

fn three_desktops(current: usize) -> Desks {
    Desks { ids: vec![1, 2, 3], names: vec!["Desktop 1".into(), "Work".into(), "Desktop 3".into()], named: vec![false, true, false], apps: vec![vec![], vec![], vec![]], windows: vec![2, 0, 1], current, full: true }
}

#[test]
fn virtual_desktops_take_no_room_on_the_bar() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    let before: Vec<(Part, f32)> = dock.stops(1600.0).iter().map(|c| (c.part, c.cx)).collect();
    // Desktops coming, and a switch between them, move nothing and draw nothing.
    for current in [1, 2, 0] {
        // As after a frame drawn.
        dock.dirty = false;
        dock.apply(DockShow::Desktops(three_desktops(current)));
        assert!(!dock.moving(), "a switch redraws nothing on the bar");
        let now: Vec<(Part, f32)> = dock.stops(1600.0).iter().map(|c| (c.part, c.cx)).collect();
        assert_eq!(now, before);
    }
    assert_eq!(before[..2].iter().map(|(p, _)| *p).collect::<Vec<_>>(), [Part::Start, Part::App(0)], "Start, then the apps");
    // Nowhere on the bar sends a window or a switch to a desktop.
    for (part, cx) in &before {
        for button in [Button::Left, Button::Middle, Button::Right] {
            let press = dock.press(1600.0, VH, (*cx, ON_BAR), button);
            assert!(!matches!(press, Some(Press::Command(DockCommand::Desk(_)))), "{part:?} {button:?}");
        }
    }
    // A drag from an app along the bar is only ever a pin moving.
    let from = centre(&dock, Part::App(0));
    assert!(!matches!(dock.moved(1600.0, from, from - 60.0), Some(DockCommand::Desk(_))));
    // A Status keeps the desktops it had, for the panel and the app menu.
    dock.apply(DockShow::Status(Box::default()));
    assert_eq!(dock.status.desks.names.len(), 3);
}

#[test]
fn another_screens_dock_has_start_its_apps_and_the_clock() {
    let mut dock = Dock::new();
    dock.set_slim();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    let parts: Vec<Part> = dock.stops(1600.0).iter().map(|c| c.part).collect();
    assert_eq!(parts, [Part::Start, Part::App(0), Part::Wallpaper, Part::Clock, Part::Desktop]);
}

#[test]
fn the_bar_stays_up_under_its_own_open_panel() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    dock.apply(DockShow::Hidden(Cover::Maximized));
    settle(&mut dock);
    assert!(dock.reveal.value < 0.01, "away over a maximized window");
    dock.hush(true);
    settle(&mut dock);
    assert!(dock.reveal.value > 0.99, "a panel of its own is open");
    dock.hush(false);
    settle(&mut dock);
    assert!(dock.reveal.value < 0.01);
}

#[test]
fn apps_grow_in_and_shrink_out() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a"), app("b")]));
    settle(&mut dock);
    assert_eq!(dock.slots.len(), 2);
    assert!(dock.slots.iter().all(|s| s.presence.value > 0.99));
    dock.apply(DockShow::Items(vec![app("a")]));
    // Still on its way out, then gone.
    assert_eq!(dock.slots.len(), 2);
    settle(&mut dock);
    assert_eq!(dock.slots.len(), 1);
}

#[test]
fn the_pointer_swells_a_cell_and_the_bar_stays_put() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a"), app("b"), app("c")]));
    settle(&mut dock);
    let (resting, _, width) = dock.layout(1600.0);
    let on_b = resting.iter().find(|c| c.part == Part::App(1)).unwrap().cx;
    dock.set_pointer(Some((on_b, 40.0)), 1600.0);
    settle(&mut dock);
    let (swollen, _, same) = dock.layout(1600.0);
    assert_eq!(same, width);
    let clock = |cells: &[Cell]| cells.iter().find(|c| c.part == Part::Clock).unwrap().cx;
    assert!((clock(&swollen) - clock(&resting)).abs() < 0.01);
    let cell = swollen.iter().find(|c| c.part == Part::App(1)).unwrap();
    assert!(cell.swell > 1.2 && cell.w > CELL);
    // A middle click opens another window, as on the taskbar; it never closes them.
    assert_eq!(dock.press(1600.0, VH, (cell.cx, ON_BAR), Button::Middle), Some(Press::Command(DockCommand::NewWindow("b".into()))));
    let shift = Mods { shift: true, ctrl: false };
    assert_eq!(dock.press_with(1600.0, VH, (cell.cx, ON_BAR), Button::Left, shift), Some(Press::Command(DockCommand::NewWindow("b".into()))));
    let both = Mods { shift: true, ctrl: true };
    assert_eq!(dock.press_with(1600.0, VH, (cell.cx, ON_BAR), Button::Left, both), Some(Press::Command(DockCommand::RunAsAdmin("b".into()))));
}

#[test]
fn the_dock_is_as_it_came_unless_set_up_otherwise() {
    let look = Look::default();
    assert_eq!((look.bar, look.icon, look.cell, look.reach, look.hop), (BAR, ICON, CELL, REACH, HOP));
    assert!((look.swell - SWELL).abs() < 1e-6);
    assert_eq!(look.rise(), 0.0, "no more room above the bar than before");
    assert_eq!(look.tall(), HEAD + 72.0);
    assert!(look.largest_icon() <= 36.0, "icons made as before");
    assert!((look.room - 1.0).abs() < 1e-6 && look.start_swells && !look.breathe);
    assert_eq!(look.smoothing, nightsky_engine::DockSmoothing::Light);
    assert_eq!(look.curve, nightsky_engine::DockCurve::Bell);
}

#[test]
fn each_curve_falls_off_as_named_and_never_past_nothing_or_all() {
    use nightsky_engine::DockCurve;
    let with = |curve| Look { curve, reach: 100.0, ..Look::default() };
    for curve in [DockCurve::Bell, DockCurve::Cosine, DockCurve::Linear, DockCurve::Exponential] {
        let look = with(curve);
        assert!((look.falloff(0.0) - 1.0).abs() < 1e-6, "{curve:?}: all of it under the pointer");
        let mut last = 1.0;
        for d in (0..400).map(|d| d as f32) {
            let f = look.falloff(d);
            assert!((0.0..=1.0).contains(&f) && f <= last + 1e-6, "{curve:?}: falls away at {d}");
            assert!((look.falloff(-d) - f).abs() < 1e-6, "{curve:?}: the same both sides");
            last = f;
        }
    }
    assert!((with(DockCurve::Bell).falloff(100.0) - (-1.0f32).exp()).abs() < 1e-6, "the bell as before");
    assert!((with(DockCurve::Cosine).falloff(50.0) - 0.5).abs() < 1e-6);
    assert_eq!(with(DockCurve::Cosine).falloff(100.0), 0.0);
    assert!((with(DockCurve::Linear).falloff(25.0) - 0.75).abs() < 1e-6);
    assert_eq!(with(DockCurve::Linear).falloff(150.0), 0.0);
    assert!(with(DockCurve::Exponential).falloff(50.0) < with(DockCurve::Bell).falloff(50.0), "sharper near the pointer");
}

#[test]
fn size_spacing_and_what_swells_are_as_set() {
    use nightsky_engine::Config;
    let look = |toml: &str| Look::of(&Config::parse(toml).unwrap().dock);
    // The cell under the pointer swollen: its swell, its width, and how
    // much room it took from the others.
    let swollen = |look: &Look, on: Part| {
        let mut dock = Dock::new();
        dock.set_look(look);
        dock.apply(DockShow::Items(vec![app("a"), app("b"), app("c")]));
        settle(&mut dock);
        let (resting, _, _) = dock.layout(1600.0);
        let cx = |cells: &[Cell], part: Part| cells.iter().find(|c| c.part == part).unwrap().cx;
        dock.set_pointer(Some((cx(&resting, on), ON_BAR)), 1600.0);
        settle(&mut dock);
        let (cells, _, _) = dock.layout(1600.0);
        let cell = cells.iter().find(|c| c.part == on).unwrap();
        (cell.swell, cell.w, cell.w - resting.iter().find(|c| c.part == on).unwrap().w)
    };
    // As it came: the neighbours make room for all of the growth.
    let (s, w, aside) = swollen(&look(""), Part::App(1));
    assert!(s > 1.2 && w > CELL && aside > 3.0, "{s} {w} {aside}");
    // Spacing 0: it swells over its neighbours, and nothing moves aside.
    let (s, w, none) = swollen(&look("[dock]\nspacing = 0\n"), Part::App(1));
    assert!(s > 1.2, "it still swells: {s}");
    assert!((w - CELL).abs() < 0.01 && none.abs() < 0.01, "nothing moves aside: {w} {none}");
    // Half: some room, less than all.
    let (_, _, half) = swollen(&look("[dock]\nspacing = 50\n"), Part::App(1));
    assert!(half > 0.5 && half < aside, "{half} against {aside}");
    // Only the apps: Start stays its size.
    assert_eq!(swollen(&look("[dock]\nmagnify_parts = \"apps\"\n"), Part::Start).0, 1.0);
    assert!(swollen(&look(""), Part::Start).0 > 1.2, "Start swells as before");
    // No magnifying at all.
    let (s, w, none) = swollen(&look("[dock]\nmagnify = 100\n"), Part::App(1));
    assert_eq!((s, w, none), (1.0, CELL, 0.0));
    // Bigger: a taller bar, wider cells, icons and the window to hold them.
    let big = look("[dock]\nheight = 64\nicon = 40\ncell = 60\nmagnify = 160\n");
    assert_eq!((big.bar, big.icon, big.cell), (64.0, 40.0, 60.0));
    assert!((big.largest_icon() - 64.0).abs() < 1e-4);
    assert!((big.rise() - ((64.0 - ICON * (1.0 + SWELL)) / 2.0 - 7.0)).abs() < 1e-4);
    assert_eq!(big.tall(), HEAD + big.rise() + 22.0 + 64.0);
    let (s, w, _) = swollen(&big, Part::App(1));
    assert!(s > 1.5 && w > 60.0, "a wide cell swollen: {s} {w}");
    let mut dock = Dock::new();
    dock.set_look(&big);
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    dock.set_pointer(Some((centre(&dock, Part::App(0)), ON_BAR)), 1600.0);
    let area = dock.area(Form::Clamp, 1600.0, VH);
    assert!((area.top - (VH - 64.0 - 8.0 - HEAD - big.rise())).abs() < 0.01, "room for the names over the bigger icons: {}", area.top);
    // A bar only taller needs no more room: the icons sit lower in it.
    assert_eq!(look("[dock]\nheight = 72\n").rise(), 0.0);
}

// A swollen icon grows upward only. For the smallest and largest of each
// size, every swell and hop, in every form and at every scale, the lit
// plate behind the icon never reaches below the bar's bottom edge (the
// screen's, where the dock sits), and the plate, a breath, a hop and the
// name over it all stay inside the window and the area that takes the
// pointer.
#[test]
fn a_swollen_icon_grows_upward_only_and_stays_in_the_window() {
    use nightsky_engine::Config;
    let vw = 1600.0;
    let mut checked = 0;
    // The least room left below the plate and above everything, in DIPs.
    let (mut below, mut over) = (f32::MAX, f32::MAX);
    for height in [40, 56, 72] {
        for icon in [16, 48] {
            for cell in [28, 96] {
                for magnify in [100, 160, 200] {
                    for hop in [0, 24] {
                        let toml = format!("[dock]\nheight = {height}\nicon = {icon}\ncell = {cell}\nmagnify = {magnify}\nhop = {hop}\n");
                        let look = Look::of(&Config::parse(&toml).unwrap().dock);
                        let vh = look.tall();
                        let mut dock = Dock::new();
                        dock.set_look(&look);
                        dock.apply(DockShow::Items(vec![app("a"), app("b"), app("c")]));
                        settle(&mut dock);
                        dock.set_pointer(Some((centre(&dock, Part::App(1)), vh - 20.0)), vw);
                        settle(&mut dock);
                        let (cells, _, total) = dock.layout(vw);
                        assert!(cells.iter().any(|c| c.swell > 1.0 + look.swell * 0.95) || look.swell == 0.0, "{toml}: one is fully swollen");
                        for form in [Form::Clamp, Form::Shutter, Form::Elbow, Form::Vee] {
                            let r = dock.body(vw, vh, form, total);
                            let w = form::well_rect(form, r);
                            let flip = r.top + r.bottom;
                            let cy = (flip - w.bottom + flip - w.top) / 2.0;
                            let area = dock.area(form, vw, vh);
                            let window = 0.0f32.max(area.top);
                            // The name's tab, 26 DIPs high.
                            let (name_top, name_bottom) = (r.top - 40.0 - look.rise(), r.top - 14.0 - look.rise());
                            assert!(name_top >= window, "{toml}{form:?}: the name inside the window, {name_top} against {window}");
                            for scale in [1.0, 1.25, 1.5, 2.0] {
                                for c in cells.iter().filter(|c| matches!(c.part, Part::Start | Part::App(_))) {
                                    let side = on_pixels((look.icon * c.swell).min(c.fit.max(12.0)), scale);
                                    for up in [0.0, BREATH] {
                                        let iy = look.stands(cy, r.bottom, c.swell, side, up, scale);
                                        let (plate_top, plate_bottom) = (iy - side / 2.0 - PLATE, iy + side / 2.0 + PLATE);
                                        let top = plate_top.min(iy - side / 2.0 - look.hop);
                                        assert!(plate_bottom <= r.bottom + 1e-3, "{toml}{form:?} at {scale}: {:?} reaches {plate_bottom}, below the bar at {}", c.part, r.bottom);
                                        assert!(top >= window - 1e-3, "{toml}{form:?} at {scale}: {:?} reaches {top}, over the window at {window}", c.part);
                                        if up == 0.0 {
                                            assert!(name_bottom <= plate_top + 1.0 / scale, "{toml}{form:?} at {scale}: the name ({name_bottom}) over {:?} ({plate_top})", c.part);
                                        }
                                        below = below.min(r.bottom - plate_bottom);
                                        over = over.min(top - window);
                                        checked += 1;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    eprintln!("{checked} icons placed: at least {below:.2} DIPs above the bar's bottom edge, {over:.2} DIPs under the window's top");
    // As it came, nothing moves: the icons stand where they did.
    let came = Look::default();
    for (cy, bottom) in [(27.5, 50.0), (25.0, 50.0), (28.5, 50.0)] {
        for s in [1.0, 1.0 + SWELL / 2.0, 1.0 + SWELL] {
            let side = ICON * s;
            let lift = (s - 1.0) / SWELL * LIFT;
            assert_eq!(came.stands(cy, bottom, s, side, 0.0, 1.0), on_pixels(cy - lift, 1.0), "as it came at {cy}, swollen {s}");
        }
    }
    // The largest: a 48 DIP icon at 200% in a 72 DIP bar stands on the
    // bar's bottom edge, its plate 110 DIPs high, the window taller to hold it.
    let largest = Look::of(&Config::parse("[dock]\nheight = 72\nicon = 48\ncell = 96\nmagnify = 200\n").unwrap().dock);
    assert_eq!(largest.largest_icon(), 96.0);
    let iy = largest.stands(36.0, 72.0, 2.0, 96.0, 0.0, 1.0);
    assert_eq!((iy - 48.0 - PLATE, iy + 48.0 + PLATE), (-38.0, 72.0), "pushed up from the bottom edge, not hanging past it");
    assert_eq!(largest.rise(), above(96.0, 72.0) - above(ICON * (1.0 + SWELL), BAR));
}

#[test]
fn smoothing_off_follows_at_once_and_a_still_pointer_breathes_when_asked() {
    use nightsky_engine::Config;
    let look = |toml: &str| Look::of(&Config::parse(toml).unwrap().dock);
    let mut dock = Dock::new();
    dock.set_look(&look("[dock]\nsmoothing = \"off\"\n"));
    dock.apply(DockShow::Items(vec![app("a"), app("b")]));
    settle(&mut dock);
    let a = centre(&dock, Part::App(0));
    dock.set_pointer(Some((a, ON_BAR)), 1600.0);
    assert_eq!((dock.x.value, dock.swell.value), (a, 1.0), "there at once");
    dock.set_pointer(Some((a + 30.0, ON_BAR)), 1600.0);
    assert_eq!(dock.x.value, a + 30.0);
    dock.set_pointer(None, 1600.0);
    assert_eq!(dock.swell.value, 0.0);
    // Breathing: nothing for half a second, then a slow rise and fall.
    assert_eq!(breath(0.0), 0.0);
    assert_eq!(breath(BREATHE_AFTER_MS - 1.0), 0.0);
    assert!((breath(BREATHE_AFTER_MS + BREATH_MS / 2.0) - BREATH).abs() < 1e-4);
    assert!(breath(BREATHE_AFTER_MS + BREATH_MS) < 1e-4);
    assert!((0..4000).all(|ms| (0.0..=BREATH + 1e-4).contains(&breath(ms as f32))));
    assert!(!dock.breathing(), "off as it came");
    dock.set_look(&look("[dock]\nbreathe = true\n"));
    assert!(!dock.breathing(), "not with the pointer away");
    dock.set_pointer(Some((a, ON_BAR)), 1600.0);
    assert!(dock.breathing() && dock.moving() && dock.rest_ms() <= 16, "frames while it breathes");
}

#[test]
fn an_opening_app_hops_as_high_as_set_or_not_at_all() {
    use nightsky_engine::Config;
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    dock.slots[0].hop = Some(Instant::now());
    assert!(dock.hopping(), "hops as it came");
    dock.set_look(&Look::of(&Config::parse("[dock]\nhop = 0\n").unwrap().dock));
    assert!(!dock.hopping(), "hop 0: it doesn't, and asks no frames for it");
    assert_eq!(Look::of(&Config::parse("[dock]\nhop = 99\n").unwrap().dock).hop, 24.0, "never higher than 24");
}

#[test]
fn the_wheel_over_an_app_turns_its_volume_and_says_so_on_it() {
    let mut dock = Dock::new();
    dock.set_look(&Look::of(&nightsky_engine::Config::parse("").unwrap().dock));
    dock.apply(DockShow::Items(vec![app("a"), app("b")]));
    settle(&mut dock);
    assert_eq!(dock.wheel_app(1600.0, 120), None, "nothing under the pointer");
    let cx = centre(&dock, Part::App(1));
    dock.set_pointer(Some((cx, ON_BAR)), 1600.0);
    assert_eq!(dock.wheel_app(1600.0, -240), Some(DockCommand::AppTurn("b".into(), -0.04)));
    assert!(dock.rested(1600.0).is_none(), "its preview waits");
    dock.apply(DockShow::AppLevel("b".into(), Some((0.46, false))));
    assert!(dock.moving(), "frames while it shows");
    assert_eq!(dock.heard_level.value, 0.46, "from its own level");
    dock.apply(DockShow::AppLevel("gone".into(), Some((1.0, false))));
    assert_eq!(dock.heard.as_ref().unwrap().0, "b", "not one of this bar's");
    // A while after the last turn it goes.
    dock.heard.as_mut().unwrap().2 = Instant::now() - HEARD * 2;
    settle(&mut dock);
    settle(&mut dock);
    assert!(dock.heard.is_none() && dock.heard_a.value < 0.01);
    assert_eq!((heard_words(Some((0.455, false))), heard_words(Some((0.4, true))), heard_words(None)), ("46%".into(), "Muted".into(), "No sound".into()));
    let shift = Mods { shift: true, ctrl: false };
    assert_eq!(dock.press_with(1600.0, VH, (cx, ON_BAR), Button::Middle, shift), Some(Press::Command(DockCommand::AppHush("b".into()))));
    // Switched off: as before.
    dock.set_look(&Look::of(&nightsky_engine::Config::parse("[dock]\napp_volume = false\n").unwrap().dock));
    assert_eq!(dock.wheel_app(1600.0, 120), None);
    assert_eq!(dock.press_with(1600.0, VH, (cx, ON_BAR), Button::Middle, shift), Some(Press::Command(DockCommand::NewWindow("b".into()))));
}

#[test]
fn a_middle_click_does_what_the_dock_is_set_to_and_only_a_new_window_hops() {
    use nightsky_engine::{Config, DockMiddle};
    let look = |toml: &str| Look::of(&Config::parse(toml).unwrap().dock);
    // (setting, Ctrl held) → what it asks.
    let k = || "b".to_string();
    assert_eq!(middle_command(&look(""), k(), false), DockCommand::NewWindow(k()), "as before");
    assert_eq!(middle_command(&look(""), k(), true), DockCommand::NewWindow(k()), "Ctrl ends nothing unless asked");
    assert_eq!(middle_command(&look("[dock]\nmiddle = \"close\"\n"), k(), false), DockCommand::MiddleClose(k()));
    assert_eq!(middle_command(&look("[dock]\nctrl_middle_ends = true\n"), k(), true), DockCommand::EndTask(k()));
    assert_eq!(middle_command(&look("[dock]\nctrl_middle_ends = true\n"), k(), false), DockCommand::NewWindow(k()));
    assert_eq!(middle_command(&look("[dock]\nmiddle = \"close\"\nctrl_middle_ends = true\n"), k(), true), DockCommand::EndTask(k()));
    // On the bar: closing doesn't hop; Shift and Ctrl+Shift are as before.
    let mut dock = Dock::new();
    dock.set_look(&Look { middle: DockMiddle::Close, ctrl_middle_ends: true, ..Look::default() });
    dock.apply(DockShow::Items(vec![app("a"), app("b")]));
    settle(&mut dock);
    let cx = centre(&dock, Part::App(1));
    assert_eq!(dock.press(1600.0, VH, (cx, ON_BAR), Button::Middle), Some(Press::Command(DockCommand::MiddleClose(k()))));
    assert!(dock.slots[1].hop.is_none(), "closing doesn't hop");
    let ctrl = Mods { shift: false, ctrl: true };
    assert_eq!(dock.press_with(1600.0, VH, (cx, ON_BAR), Button::Middle, ctrl), Some(Press::Command(DockCommand::EndTask(k()))));
    let shift = Mods { shift: true, ctrl: false };
    assert_eq!(dock.press_with(1600.0, VH, (cx, ON_BAR), Button::Left, shift), Some(Press::Command(DockCommand::NewWindow(k()))));
    assert!(dock.slots[1].hop.is_some(), "a new window hops");
}

/// Project Night Sky's Start opening over the bar puts away what the bar shows over it:
/// its opening is told once, for the overlay to close the panel (a preview of
/// an app's windows); no preview comes from resting on an app while it's open;
/// and the name label stays away. Once it's gone, resting shows a preview
/// again.
#[test]
fn nightskys_start_opening_puts_away_the_bars_previews() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    let (cells, ..) = dock.layout(1600.0);
    let on_a = cells.iter().find(|c| c.part == Part::App(0)).unwrap().cx;
    dock.set_pointer(Some((on_a, 40.0)), 1600.0);
    dock.resting = Some((Part::App(0), Instant::now() - std::time::Duration::from_secs(2)));
    assert!(dock.rested(1600.0).is_some(), "resting on an app shows its windows");
    assert!(dock.set_ours_open(true), "its opening is told");
    assert!(!dock.set_ours_open(true), "once");
    assert!(dock.rested(1600.0).is_none(), "no preview over Start");
    dock.hush(false);
    settle(&mut dock);
    assert!(dock.label.value < 0.01, "no name label over Start");
    assert!(!dock.set_ours_open(false), "its going isn't an opening");
    dock.resting = Some((Part::App(0), Instant::now() - std::time::Duration::from_secs(2)));
    assert!(dock.rested(1600.0).is_some(), "once it's gone, resting shows them again");
}

#[test]
fn a_clicked_app_shows_no_preview_until_the_pointer_has_left_it() {
    let mut item = app("b");
    item.windows = vec![(7, "One".into())];
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a"), item]));
    settle(&mut dock);
    let (cells, ..) = dock.layout(1600.0);
    let (on_a, on_b) = (cells.iter().find(|c| c.part == Part::App(0)).unwrap().cx, cells.iter().find(|c| c.part == Part::App(1)).unwrap().cx);
    dock.set_pointer(Some((on_b, 40.0)), 1600.0);
    dock.resting = Some((Part::App(1), Instant::now() - std::time::Duration::from_secs(2)));
    assert!(dock.rested(1600.0).is_some());
    dock.press(1600.0, VH, (on_b, ON_BAR), Button::Left);
    assert!(dock.rested(1600.0).is_none(), "the click is the answer; no preview over it");
    dock.set_pointer(Some((on_a, 40.0)), 1600.0);
    dock.set_pointer(Some((on_b, 40.0)), 1600.0);
    dock.resting = Some((Part::App(1), Instant::now() - std::time::Duration::from_secs(2)));
    assert!(dock.rested(1600.0).is_some(), "back again, it shows");
}

#[test]
fn win_n_presses_the_clock_as_a_click_does() {
    use crate::island::panel::PanelKind as P;
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    assert!(!dock.apply(DockShow::Toggle(P::Calendar)), "nothing on the bar changes");
    let clock = dock.at_rest(1600.0).0.iter().find(|c| c.part == Part::Clock).unwrap().cx;
    match dock.press_for(&P::Calendar, 1600.0) {
        Some(Press::Panel(P::Calendar, at)) => assert_eq!(at, clock, "over the clock"),
        other => panic!("{other:?}"),
    }
    assert_eq!(dock.pressed.map(|p| p.0), Some(Part::Clock), "it lights");
    assert!(dock.press_for(&P::Desktops, 1600.0).is_none(), "no part opens it");
}

#[test]
fn quick_settings_opens_over_the_sound_and_from_a_right_click_on_the_system() {
    use crate::island::panel::PanelKind as P;
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    let (cells, ..) = dock.layout(1600.0);
    let x = |part: Part| cells.iter().find(|c| c.part == part).unwrap().cx;
    match dock.press_for(&P::Quick, 1600.0) {
        Some(Press::Panel(P::Quick, at)) => assert_eq!(at, x(Part::Sound), "Win+A opens it over the sound"),
        other => panic!("{other:?}"),
    }
    for part in [Part::Wifi, Part::Sound, Part::Power] {
        let got = dock.press(1600.0, VH, (x(part), ON_BAR), Button::Right);
        assert!(matches!(got, Some(Press::Panel(P::Quick, _))), "{part:?}: {got:?}");
    }
}

#[test]
fn the_system_lives_behind_the_arrow_the_cluster_and_the_clock() {
    use crate::island::panel::PanelKind as P;
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    let (cells, ..) = dock.layout(1600.0);
    let x = |part: Part| cells.iter().find(|c| c.part == part).unwrap().cx;
    let mut press = |part: Part| dock.press(1600.0, VH, (x(part), ON_BAR), Button::Left);
    assert!(matches!(press(Part::Arrow), Some(Press::Panel(P::Tray, _))));
    assert!(matches!(press(Part::Wifi), Some(Press::Panel(P::Links, _))));
    assert!(matches!(press(Part::Sound), Some(Press::Panel(P::Sound, _))));
    assert!(matches!(press(Part::Power), Some(Press::Panel(P::Power, _))));
    assert!(matches!(press(Part::Clock), Some(Press::Panel(P::Calendar, _))));
    assert!(matches!(press(Part::Desktop), Some(Press::Command(DockCommand::Keys(_)))));
}

/// The wallpaper's part sits before the clock on every screen's dock,
/// unless `[dock] wallpaper` is off; it takes no other part's room.
#[test]
fn the_wallpaper_sits_before_the_clock_unless_turned_off() {
    let parts = |dock: &Dock| -> Vec<Part> { dock.at_rest(1600.0).0.iter().map(|c| c.part).filter(|p| !matches!(p, Part::Start | Part::App(_))).collect() };
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    assert_eq!(parts(&dock), [Part::Arrow, Part::Wifi, Part::Sound, Part::Power, Part::Wallpaper, Part::Clock, Part::Desktop]);
    let width = |dock: &Dock| dock.at_rest(1600.0).0.iter().map(|c| c.w).sum::<f32>();
    let with = width(&dock);
    dock.set_look(&Look { wallpaper: false, ..Look::default() });
    settle(&mut dock);
    assert_eq!(parts(&dock), [Part::Arrow, Part::Wifi, Part::Sound, Part::Power, Part::Clock, Part::Desktop]);
    assert!((with - width(&dock) - WALL).abs() < 0.5, "only its own room: {with} vs {}", width(&dock));
    let mut slim = Dock::new();
    slim.set_slim();
    slim.set_look(&Look { wallpaper: false, ..Look::default() });
    slim.apply(DockShow::Items(vec![app("a")]));
    settle(&mut slim);
    assert_eq!(parts(&slim), [Part::Clock, Part::Desktop]);
}

/// A click opens the picker, a middle click shuffles, a right click opens
/// its menu; each says where along the screen it was, for the transition.
#[test]
fn the_wallpapers_clicks_pick_shuffle_and_open_its_menu() {
    use crate::island::panel::PanelKind as P;
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    let (cells, ..) = dock.layout(1600.0);
    let cx = cells.iter().find(|c| c.part == Part::Wallpaper).unwrap().cx;
    dock.last_vw = 1600.0;
    match dock.press(1600.0, VH, (cx, ON_BAR), Button::Left) {
        Some(Press::Command(DockCommand::Wallpaper(a, x))) => {
            assert_eq!(a, "wallpaper:pick");
            assert!((x - cx / 1600.0).abs() < 1e-4 && x > 0.5, "near the right end: {x}");
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(dock.press(1600.0, VH, (cx, ON_BAR), Button::Middle), Some(Press::Command(DockCommand::Wallpaper(a, _))) if a == "wallpaper:shuffle"));
    assert!(matches!(dock.press(1600.0, VH, (cx, ON_BAR), Button::Right), Some(Press::Panel(P::Wallpaper, at)) if at == cx));
}

/// The wheel over it: down the next, up the one before, one change a
/// notch, a touchpad's small steps adding up; elsewhere nothing.
#[test]
fn the_wheel_over_the_wallpaper_steps_through_them_a_notch_at_a_time() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    let x = |d: &Dock, part: Part| d.at_rest(1600.0).0.iter().find(|c| c.part == part).unwrap().cx;
    let names = |v: Vec<DockCommand>| -> Vec<String> { v.into_iter().map(|c| match c { DockCommand::Wallpaper(a, _) => a, other => panic!("{other:?}") }).collect() };
    let on = x(&dock, Part::Wallpaper);
    dock.set_pointer(Some((on, ON_BAR)), 1600.0);
    assert_eq!(names(dock.wheel_wallpaper(1600.0, -120)), ["wallpaper:next"]);
    assert_eq!(names(dock.wheel_wallpaper(1600.0, 240)), ["wallpaper:previous", "wallpaper:previous"]);
    assert!(dock.wheel_wallpaper(1600.0, -60).is_empty(), "half a notch");
    assert_eq!(names(dock.wheel_wallpaper(1600.0, -60)), ["wallpaper:next"], "the other half");
    let sound = x(&dock, Part::Sound);
    dock.set_pointer(Some((sound, ON_BAR)), 1600.0);
    assert!(dock.wheel_wallpaper(1600.0, -120).is_empty(), "the speaker's wheel is the volume's");
}

/// Its small picture is loaded with the apps' icons, only while it's on the bar.
#[test]
fn the_wallpapers_small_picture_is_asked_for_with_the_icons() {
    let mut dock = Dock::new();
    let wall = WallMenu { thumb: "C:\\pictures\\sea.jpg".into(), ..WallMenu::default() };
    dock.apply(DockShow::Status(Box::new(DockStatus { wall, ..DockStatus::default() })));
    assert!(dock.wanted().contains(&"C:\\pictures\\sea.jpg".to_string()));
    dock.set_look(&Look { wallpaper: false, ..Look::default() });
    assert!(!dock.wanted().contains(&"C:\\pictures\\sea.jpg".to_string()));
}

#[test]
fn a_click_above_the_bar_is_not_a_click_on_it() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    let icon = dock.at_rest(1600.0).0.iter().find(|c| c.part == Part::App(0)).unwrap().cx;
    let top = VH - BAR - 8.0;
    assert_eq!(dock.press(1600.0, VH, (icon, 10.0), Button::Left), None);
    assert_eq!(dock.press(1600.0, VH, (icon, top - RISE - 1.0), Button::Right), None);
    // A plate risen out of the bar is still the bar.
    assert!(dock.press(1600.0, VH, (icon, top - RISE + 1.0), Button::Left).is_some());
}

#[test]
fn a_plate_sinks_back_when_the_pointer_moves_on() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a"), app("b")]));
    settle(&mut dock);
    let x = |d: &Dock, part: Part| d.at_rest(1600.0).0.iter().find(|c| c.part == part).unwrap().cx;
    let on_a = x(&dock, Part::App(0));
    dock.set_pointer(Some((on_a, 40.0)), 1600.0);
    settle(&mut dock);
    assert!(dock.light_of(Part::App(0)) > 0.99);
    let on_b = x(&dock, Part::App(1));
    dock.set_pointer(Some((on_b, 40.0)), 1600.0);
    dock.step(1.0 / 120.0);
    assert!(dock.light_of(Part::App(0)) > 0.5, "still there a moment later");
    settle(&mut dock);
    assert_eq!(dock.lights.len(), 1);
}

fn pinned(key: &str) -> DockItem {
    DockItem { windows: Vec::new(), pinned: true, ..app(key) }
}

#[test]
fn the_knob_goes_along_the_bar_and_round() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a"), app("b")]));
    dock.apply(DockShow::Status(Box::new(DockStatus { wifi_on: Some(true), ..DockStatus::default() })));
    settle(&mut dock);
    assert_eq!(dock.dial_part(1600.0), None);
    dock.nav_start();
    let mut seen = vec![dock.dial_part(1600.0).unwrap()];
    for _ in 0..9 {
        dock.nav_turn(true, 1600.0);
        seen.push(dock.dial_part(1600.0).unwrap());
    }
    assert_eq!(seen, [Part::Start, Part::App(0), Part::App(1), Part::Arrow, Part::Wifi, Part::Sound, Part::Power, Part::Wallpaper, Part::Clock, Part::Desktop]);
    dock.nav_turn(true, 1600.0);
    assert_eq!(dock.dial_part(1600.0), Some(Part::Start));
    dock.nav_turn(false, 1600.0);
    assert_eq!(dock.dial_part(1600.0), Some(Part::Desktop));
}

#[test]
fn a_pc_with_no_wifi_has_no_stop_for_it() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    assert!(dock.stops(1600.0).iter().all(|c| c.part != Part::Wifi));
}

#[test]
fn with_no_wifi_bluetooth_or_a_cable_still_has_its_spot() {
    let bluetooth = DockStatus { bluetooth_on: Some(true), ..DockStatus::default() };
    assert!(has_network_spot(&bluetooth));
    assert_eq!(network_icon(&bluetooth), "bluetooth");
    let cable = DockStatus { wired: true, wifi_on: Some(true), ..DockStatus::default() };
    assert_eq!(network_icon(&cable), "ethernet", "on a cable, with Wi-Fi on but not joined");
    let both = DockStatus { wired: true, wifi_on: Some(true), network: Some(("Home".into(), 80)), ..DockStatus::default() };
    assert_eq!(network_icon(&both), "wifi4");
}

#[test]
fn a_click_opens_what_the_cell_holds() {
    use crate::island::panel::PanelKind as P;
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a"), pinned("b")]));
    dock.apply(DockShow::Status(Box::new(DockStatus { wifi_on: Some(true), ..DockStatus::default() })));
    settle(&mut dock);
    dock.nav_start();
    let go = |dock: &mut Dock, part: Part| {
        while dock.dial_part(1600.0) != Some(part) {
            dock.nav_turn(true, 1600.0);
        }
        dock.nav_click(1600.0)
    };
    // Its windows, where each can be picked, rather than guessing which.
    assert!(matches!(go(&mut dock, Part::App(0)), Some(Press::Panel(P::Preview(key), _)) if key == "a"));
    // Nothing open: it opens.
    assert_eq!(go(&mut dock, Part::App(1)), Some(Press::Command(DockCommand::Activate("b".into()))));
    assert!(matches!(go(&mut dock, Part::Arrow), Some(Press::Panel(P::Tray, _))));
    assert!(matches!(go(&mut dock, Part::Wifi), Some(Press::Panel(P::Links, _))));
    assert!(matches!(go(&mut dock, Part::Sound), Some(Press::Panel(P::Sound, _))));
    assert!(matches!(go(&mut dock, Part::Power), Some(Press::Panel(P::Power, _))));
    // The wallpaper: the picker, as a click does; its menu from the menu key.
    assert!(matches!(go(&mut dock, Part::Wallpaper), Some(Press::Command(DockCommand::Wallpaper(a, _))) if a == "wallpaper:pick"));
    assert!(matches!(dock.nav_menu(1600.0), Some(Press::Panel(P::Wallpaper, _))));
    assert!(matches!(go(&mut dock, Part::Clock), Some(Press::Panel(P::Calendar, _))));
    assert!(matches!(go(&mut dock, Part::Desktop), Some(Press::Command(DockCommand::Keys(_)))));
}

#[test]
fn the_dial_brings_a_hidden_bar_up_and_it_goes_again_after() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    dock.apply(DockShow::Hidden(Cover::Maximized));
    settle(&mut dock);
    assert!(dock.reveal.value < 0.02);
    dock.nav_start();
    settle(&mut dock);
    assert!(dock.reveal.value > 0.98);
    dock.nav_stop();
    settle(&mut dock);
    assert!(dock.reveal.value < 0.02);
}

#[test]
fn a_game_takes_the_whole_dock_away_and_the_dial_brings_it_back() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    assert!(!dock.off_screen());
    dock.apply(DockShow::Hidden(Cover::Maximized));
    dock.apply(DockShow::Game(true));
    assert!(dock.moving(), "it slides away first");
    assert!(!dock.off_screen());
    settle(&mut dock);
    assert!(dock.off_screen(), "and then its window goes");
    // The dial's Taskbar action, over the game.
    dock.nav_start();
    assert!(!dock.off_screen());
    settle(&mut dock);
    assert!(dock.reveal.value > 0.98);
    dock.nav_stop();
    settle(&mut dock);
    assert!(dock.off_screen());
    dock.apply(DockShow::Game(false));
    dock.apply(DockShow::Hidden(Cover::Open));
    settle(&mut dock);
    assert!(dock.reveal.value > 0.98 && !dock.off_screen());
}

#[test]
fn a_maximized_window_leaves_the_strip_that_brings_the_dock_back() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    dock.apply(DockShow::Hidden(Cover::Maximized));
    settle(&mut dock);
    assert!(!dock.off_screen(), "its window stays, for the strip");
    let strip = dock.area(Form::Clamp, 1600.0, VH);
    assert_eq!(strip.bottom - strip.top, 3.0);
}

#[test]
fn over_full_screen_nothing_at_the_edge_brings_the_dock_back() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    dock.apply(DockShow::Hidden(Cover::FullScreen));
    // While it slides away the edge already takes nothing.
    let going = dock.area(Form::Clamp, 1600.0, VH);
    assert_eq!(going.bottom - going.top, 0.0, "no strip while it goes");
    settle(&mut dock);
    assert!(dock.off_screen(), "once away its window comes down");
    // The pointer at the bottom edge, from aiming a wheel or a player's seek
    // bar: nothing reaches a window that isn't there, and nothing comes up.
    assert_eq!(dock.area(Form::Clamp, 1600.0, VH).bottom, 0.0);
    settle(&mut dock);
    assert!(dock.reveal.value < 0.02 && dock.off_screen());
    // The dial brings it up on purpose, and it goes again after.
    dock.nav_start();
    assert!(!dock.off_screen());
    settle(&mut dock);
    assert!(dock.reveal.value > 0.98);
    dock.nav_stop();
    settle(&mut dock);
    assert!(dock.off_screen());
    // Out of full screen it comes back by itself.
    dock.apply(DockShow::Hidden(Cover::Open));
    settle(&mut dock);
    assert!(dock.reveal.value > 0.98 && !dock.off_screen());
}

#[test]
fn a_panel_opened_over_full_screen_holds_the_bar_until_it_closes() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    dock.apply(DockShow::Hidden(Cover::FullScreen));
    settle(&mut dock);
    dock.hush(true);
    settle(&mut dock);
    assert!(dock.reveal.value > 0.98, "a panel a key or the dial opened is over its bar");
    dock.hush(false);
    settle(&mut dock);
    assert!(dock.off_screen(), "and with it closed, the bar goes again");
}

#[test]
fn with_reduced_motion_it_still_draws_the_frame_that_clears_it() {
    motion::set_feel(nightsky_theme::Motion::Snap, true);
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    settle(&mut dock);
    dock.finished_frame();
    dock.apply(DockShow::Hidden(Cover::Maximized));
    let owed = dock.moving();
    dock.finished_frame();
    let paid = !dock.moving();
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    assert!(owed, "it jumped away, and the last picture is still on screen");
    assert!(paid, "once that frame is drawn there's nothing more to draw");
}

#[test]
fn a_covered_dock_comes_back_for_the_pointer() {
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![app("a")]));
    dock.apply(DockShow::Hidden(Cover::Maximized));
    settle(&mut dock);
    assert!(dock.reveal.value < 0.02);
    dock.set_pointer(Some((800.0, 120.0)), 1600.0);
    settle(&mut dock);
    assert!(dock.reveal.value > 0.98);
}
