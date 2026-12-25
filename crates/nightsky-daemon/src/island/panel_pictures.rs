use super::*;
use crate::island::dock::{Dock, DockShow};

fn settle(panel: &mut Panel) {
    for _ in 0..600 {
        panel.step(1.0 / 120.0);
    }
}

/// Strips of the panels' motion, written to `NIGHTSKY_PREVIEW_DIR` when it's set,
/// at 125%, a frame every 8 ms, in Graphite and Washi: the calendar opening
/// (Heavy, a pixel past its place at the impact) and closing (a Heavy close),
/// the Wi-Fi switch turned off and on (a Detent, at 3x), and Clear all on four
/// notifications (each Medium, a cascade step after the one above)
/// (`panel-{theme}-{what}-every8ms.png`).
#[test]
fn m2_panel_strips() {
    use crate::island::gfx::Offscreen;
    use crate::island::strips::{self, Frame, Mark};
    let Some(dir) = strips::dir() else { return };
    let scale = 1.25f32;
    let (pw, ph) = ((CANVAS.0 * scale) as u32, (CANVAS.1 * scale) as u32);
    let note = |id: u32, app: &str, title: &str| nightsky_win::system::Note { id, app: app.into(), app_id: String::new(), title: title.into(), text: "Something happened a moment ago".into(), ..Default::default() };
    let notes = vec![note(1, "Chat", "New message"), note(2, "Mail", "Meeting at 3"), note(3, "Files", "Copy finished"), note(4, "Music", "Now playing")];
    let status = DockStatus { notes: Some(notes), wifi_on: Some(true), ..DockStatus::default() };
    let off_status = DockStatus { wifi_on: Some(false), ..DockStatus::default() };
    let (on, off) = (Seen { status: &status, tray: &[], item: None }, Seen { status: &off_status, tray: &[], item: None });
    let heavy = Move::new(Class::HeavyOpen);
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light)] {
        let t = Arc::new(nightsky_theme::resolve_for(id, &[], mode).0);
        let back = strips::backdrop(mode == nightsky_theme::Mode::Light);
        let mut stage = Offscreen::new(pw, ph, scale).unwrap();
        stage.set_theme(t.clone());
        let fresh = |kind: PanelKind| {
            let mut panel = Panel::new();
            panel.origin = Some((0, 0, scale));
            panel.set_room(600.0);
            panel.open_it(kind, CANVAS.0 / 2.0);
            panel
        };
        // The pixels round the panel at rest, to the window's foot.
        let round = |panel: &Panel, seen: &Seen| {
            let r = panel.place(seen, 2000.0).1;
            let (x, y) = (((r.left - 12.0) * scale).max(0.0) as u32, ((r.top - 12.0) * scale).max(0.0) as u32);
            (x, y, (((r.right + 12.0) * scale) as u32).min(pw) - x, ph - y)
        };
        let run = |stage: &mut Offscreen, panel: &mut Panel, seen: &Seen, last: u32, area: (u32, u32, u32, u32), mark: &dyn Fn(f32) -> Mark, at: &mut dyn FnMut(&mut Panel, f32)| {
            let mut frames = Vec::new();
            for ms in strips::times(last) {
                if ms > 0.0 {
                    panel.step(strips::EVERY as f32 / 1000.0);
                }
                at(panel, ms);
                let px = stage.render(|g| panel.draw(g, seen, CANVAS.0, &|_| None)).unwrap();
                frames.push(Frame { pixels: strips::crop(&px, pw, area), ms, mark: mark(ms) });
            }
            frames
        };
        // The calendar with its notifications, opening and closing.
        let mut panel = fresh(PanelKind::Calendar);
        let mut rest = fresh(PanelKind::Calendar);
        settle(&mut rest);
        let area = round(&rest, &on);
        let frames = run(&mut stage, &mut panel, &on, 304, area, &|ms| if ms >= heavy.still_ms() { Mark::Still } else if ms >= heavy.ms { Mark::Landing } else { Mark::Moving }, &mut |_, _| {});
        strips::save(&dir, &format!("panel-{id}-open-every8ms.png"), &frames, (area.2, area.3), 8, 304.0, 1, back);
        panel.close();
        let close = Move::new(Class::HeavyClose).ms;
        let frames = run(&mut stage, &mut panel, &on, 160, area, &|ms| if ms >= close { Mark::Still } else { Mark::Moving }, &mut |_, _| {});
        strips::save(&dir, &format!("panel-{id}-close-every8ms.png"), &frames, (area.2, area.3), 8, 160.0, 1, back);
        // Clear all: each note goes as Medium, a cascade step after the one above.
        let mut panel = fresh(PanelKind::Calendar);
        settle(&mut panel);
        stage.render(|g| panel.draw(g, &on, CANVAS.0, &|_| None)).unwrap();
        let gone = Move::new(Class::Medium).ms + 3.0 * cascade_ms();
        let frames = run(&mut stage, &mut panel, &on, 296, area, &|ms| if ms >= gone { Mark::Still } else { Mark::Moving }, &mut |panel, ms| {
            panel.clear_all = Some(std::time::Instant::now() - std::time::Duration::from_secs_f32(ms / 1000.0));
        });
        strips::save(&dir, &format!("panel-{id}-clear-all-every8ms.png"), &frames, (area.2, area.3), 8, 296.0, 1, back);
        // The Wi-Fi switch, off and back on, at 3x.
        let mut panel = fresh(PanelKind::Links);
        settle(&mut panel);
        stage.render(|g| panel.draw(g, &on, CANVAS.0, &|_| None)).unwrap();
        let line = panel.hits.iter().find(|(_, h)| matches!(h, Hit::Do(DockCommand::Wifi(_)))).map(|(r, _)| *r).unwrap();
        let x = ((line.right - 76.0) * scale) as u32;
        let area = (x, ((line.top - 2.0) * scale) as u32, ((line.right + 4.0) * scale) as u32 - x, (36.0 * scale) as u32);
        let detent = Move::new(Class::Detent).ms;
        let still = |ms: f32| if ms >= detent { Mark::Still } else { Mark::Moving };
        let frames = run(&mut stage, &mut panel, &off, 160, area, &still, &mut |_, _| {});
        strips::save(&dir, &format!("panel-{id}-switch-off-every8ms-x3.png"), &frames, (area.2, area.3), 7, 160.0, 3, back);
        let frames = run(&mut stage, &mut panel, &on, 160, area, &still, &mut |_, _| {});
        strips::save(&dir, &format!("panel-{id}-switch-on-every8ms-x3.png"), &frames, (area.2, area.3), 7, 160.0, 3, back);
    }
}

/// Strips of the panel's blast doors, written to `NIGHTSKY_PREVIEW_DIR` when it's
/// set, at 125%, a frame every 8 ms, in Graphite and Washi: the whole panel
/// opening and closing with them
/// (`panel-{theme}-doors-{open|close}-every8ms.png`), and at 3x its left edge
/// as they open (their impact's light as they land, red) and its middle as they
/// close and meet (`...-x3.png`).
#[test]
fn m3_panel_door_strips() {
    use crate::island::gfx::{Offscreen, in_our_fonts};
    use crate::island::mass::LIGHT_CUT_MS;
    use crate::island::strips::{self, Frame, Mark};
    let Some(dir) = strips::dir() else { return };
    let scale = 1.25f32;
    let (pw, ph) = ((CANVAS.0 * scale) as u32, (CANVAS.1 * scale) as u32);
    let status = DockStatus { wifi_on: Some(true), ..DockStatus::default() };
    let seen = Seen { status: &status, tray: &[], item: None };
    let (heavy, close) = (Move::new(Class::HeavyOpen), Move::new(Class::HeavyClose));
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let open_mark = |ms: f32| if ms >= heavy.ms + LIGHT_CUT_MS { Mark::Still } else if ms >= heavy.ms && ms < heavy.still_ms() { Mark::Landing } else { Mark::Moving };
    let close_mark = |ms: f32| if ms >= close.ms { Mark::Still } else { Mark::Moving };
    for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light)] {
        let t = Arc::new(in_our_fonts(nightsky_theme::resolve_for(id, &[], mode).0));
        assert!(t.island_doors, "{id} has doors");
        let back = strips::backdrop(mode == nightsky_theme::Mode::Light);
        let mut stage = Offscreen::new(pw, ph, scale).unwrap();
        stage.set_theme(t.clone());
        let fresh = || {
            let mut panel = Panel::new();
            panel.origin = Some((0, 0, scale));
            panel.set_room(600.0);
            panel.open_it(PanelKind::Links, CANVAS.0 / 2.0);
            panel
        };
        let mut rest = fresh();
        settle(&mut rest);
        let r = rest.place(&seen, 2000.0).1;
        let px = |v: f32| (v * scale).max(0.0) as u32;
        let whole = (px(r.left - 12.0), px(r.top - 12.0), px(r.right + 12.0).min(pw) - px(r.left - 12.0), ph - px(r.top - 12.0));
        let mid = (r.top + r.bottom) / 2.0;
        let edge = (px(r.left - 6.0), px(mid - 28.0), px(64.0), px(56.0));
        let seam = (px((r.left + r.right) / 2.0 - 32.0), px(mid - 28.0), px(64.0), px(56.0));
        let run = |stage: &mut Offscreen, panel: &mut Panel, last: u32, areas: &[(u32, u32, u32, u32)], mark: &dyn Fn(f32) -> Mark| {
            let mut frames: Vec<Vec<Frame>> = areas.iter().map(|_| Vec::new()).collect();
            for ms in strips::times(last) {
                if ms > 0.0 {
                    panel.step(strips::EVERY as f32 / 1000.0);
                }
                let shot = stage.render(|g| panel.draw(g, &seen, CANVAS.0, &|_| None)).unwrap();
                for (f, area) in frames.iter_mut().zip(areas) {
                    f.push(Frame { pixels: strips::crop(&shot, pw, *area), ms, mark: mark(ms) });
                }
            }
            frames
        };
        let mut panel = fresh();
        let [open, open_edge] = <[Vec<Frame>; 2]>::try_from(run(&mut stage, &mut panel, 352, &[whole, edge], &open_mark)).ok().unwrap();
        strips::save(&dir, &format!("panel-{id}-doors-open-every8ms.png"), &open, (whole.2, whole.3), 8, 352.0, 1, back);
        strips::save(&dir, &format!("panel-{id}-doors-open-edge-every8ms-x3.png"), &open_edge, (edge.2, edge.3), 9, 352.0, 3, back);
        panel.close();
        let [shut, shut_seam] = <[Vec<Frame>; 2]>::try_from(run(&mut stage, &mut panel, 160, &[whole, seam], &close_mark)).ok().unwrap();
        strips::save(&dir, &format!("panel-{id}-doors-close-every8ms.png"), &shut, (whole.2, whole.3), 8, 160.0, 1, back);
        strips::save(&dir, &format!("panel-{id}-doors-close-middle-every8ms-x3.png"), &shut_seam, (seam.2, seam.3), 7, 160.0, 3, back);
    }
}

/// Draws Quick Settings to pictures in NIGHTSKY_SHOTS: in three themes, as
/// it opens, with the accessibility shortcuts open, with Bluetooth asking
/// before it goes off under the dial, a PC with a hotspot and nothing
/// read yet; then on a 1600 wide screen at each place it can stand.
#[test]
#[ignore = "draws to pictures for a look (needs NIGHTSKY_SHOTS)"]
fn draws_quick_settings_for_a_look() {
    use nightsky_win::quick::{Access, State};
    let Ok(dir) = std::env::var("NIGHTSKY_SHOTS") else { return };
    // SAFETY: COM for this test thread, for writing the pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let dir = std::path::PathBuf::from(dir);
    let (w, h) = (CANVAS.0 as u32, CANVAS.1 as u32);
    let mut status = super::tests::quick_status();
    status.volume = 0.42;
    status.brightness = Some(70);
    status.battery = Some((76, false));
    status.outputs = vec![("a".into(), "Speakers".into(), true)];
    status.awake = AwakeState { offered: true, until: Some("Until 23:40".into()), apps: vec![("blender.exe".into(), "Blender".into()), ("obs64.exe".into(), "OBS Studio".into())], ..AwakeState::default() };
    let mut hotspot = status.clone();
    hotspot.quick = State { airplane: Some(true), night_light: Some(false), dnd: Some(true), hotspot: Some(true), saver: Some(true), access: Access::ALL.iter().map(|a| (*a, *a == Access::LiveCaptions)).collect() };
    hotspot.wifi_on = Some(false);
    hotspot.network = None;
    hotspot.battery = None;
    hotspot.brightness = None;
    let unread = DockStatus { volume: 0.2, ..DockStatus::default() };
    let mut dial = status.clone();
    dial.dial = true;
    // Only the bottom of the canvas has anything in it.
    let cut = |pixels: &[u8]| -> (Vec<u8>, u32) {
        let keep = 420u32;
        (pixels[((h - keep) * w * 4) as usize..].to_vec(), keep)
    };
    for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light), ("bridge", nightsky_theme::Mode::Dark)] {
        let theme = Arc::new(nightsky_theme::resolve_for(id, &[], mode).0);
        let mut stage = crate::island::gfx::Offscreen::new(w, h, 1.0).unwrap();
        stage.set_theme(theme.clone());
        let mut shoot = |panel: &mut Panel, status: &DockStatus, name: &str| {
            let seen = Seen { status, tray: &[], item: None };
            let pixels = stage.render(|g| panel.draw(g, &seen, CANVAS.0, &|_| None)).unwrap();
            let (pixels, kh) = cut(&pixels);
            nightsky_win::image::save_png(&dir.join(format!("quick-{id}-{name}.png")), &pixels, w, kh).unwrap();
        };
        let mut panel = Panel::new();
        panel.set_room(600.0);
        panel.open_it(PanelKind::Quick, CANVAS.0 / 2.0);
        for _ in 0..9 {
            panel.step(1.0 / 120.0);
        }
        shoot(&mut panel, &status, "opening");
        settle(&mut panel);
        shoot(&mut panel, &status, "open");
        panel.activate(Hit::AccessMore, Button::Left);
        settle(&mut panel);
        shoot(&mut panel, &status, "accessibility");
        panel.activate(Hit::AwakeMore, Button::Left);
        settle(&mut panel);
        shoot(&mut panel, &status, "awake");
        panel.activate(Hit::AccessMore, Button::Left);
        let mut warned = Panel::new();
        warned.set_room(600.0);
        warned.open_it(PanelKind::Quick, CANVAS.0 / 2.0);
        settle(&mut warned);
        let off = quick_tiles(&dial, &[], None, None, false).into_iter().find(|t| t.key == "bt").unwrap().hit;
        warned.activate(off, Button::Left);
        settle(&mut warned);
        shoot(&mut warned, &dial, "bluetooth-asks");
        let mut other = Panel::new();
        other.set_room(600.0);
        other.open_it(PanelKind::Quick, CANVAS.0 / 2.0);
        other.activate(Hit::AccessMore, Button::Left);
        settle(&mut other);
        shoot(&mut other, &hotspot, "hotspot-pc");
        let mut nothing = Panel::new();
        nothing.set_room(600.0);
        nothing.open_it(PanelKind::Quick, CANVAS.0 / 2.0);
        settle(&mut nothing);
        shoot(&mut nothing, &unread, "nothing-read");
    }
    // Where it stands on a 1600 wide screen, its part (the speaker) at 1100.
    let theme = Arc::new(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0);
    let mut stage = crate::island::gfx::Offscreen::new(w, h, 1.0).unwrap();
    stage.set_theme(theme);
    let seen = Seen { status: &status, tray: &[], item: None };
    let screen_w = 1600u32;
    for (name, at, shift) in [("part", nightsky_engine::Along::Part, 0), ("left", nightsky_engine::Along::Left, 0), ("centre", nightsky_engine::Along::Centre, 0), ("right", nightsky_engine::Along::Right, -40)] {
        let mut panel = Panel::new();
        panel.aims.quick = nightsky_engine::Aim { at, shift };
        panel.set_room(600.0);
        panel.open_it(PanelKind::Quick, 1100.0);
        settle(&mut panel);
        let (left, _) = panel.place(&seen, screen_w as f32);
        let pixels = stage.render(|g| panel.draw(g, &seen, screen_w as f32, &|_| None)).unwrap();
        let (pixels, kh) = cut(&pixels);
        // The screen: a dark field, the speaker's place marked under it.
        let mut out = vec![0u8; (screen_w * kh * 4) as usize];
        for y in 0..kh {
            for x in 0..screen_w {
                let o = ((y * screen_w + x) * 4) as usize;
                let mark = (1098..1102).contains(&x) && y >= kh - 8;
                out[o..o + 4].copy_from_slice(&if mark { [80, 200, 255, 255] } else { [40, 36, 34, 255] });
            }
        }
        for y in 0..kh {
            for x in 0..w {
                let sx = left as i64 + x as i64;
                if !(0..screen_w as i64).contains(&sx) {
                    continue;
                }
                let i = ((y * w + x) * 4) as usize;
                let a = u32::from(pixels[i + 3]);
                let o = ((y * screen_w) as usize + sx as usize) * 4;
                for c in 0..3 {
                    out[o + c] = (u32::from(pixels[i + c]) + u32::from(out[o + c]) * (255 - a) / 255) as u8;
                }
            }
        }
        nightsky_win::image::save_png(&dir.join(format!("quick-aim-{name}.png")), &out, screen_w, kh).unwrap();
    }
}

/// Draws the calendar, a list and the bar to pictures in NIGHTSKY_SHOTS, to
/// look at how they come out.
#[test]
#[ignore = "draws to pictures for a look (needs NIGHTSKY_SHOTS)"]
fn draws_the_panels_and_the_bar_for_a_look() {
    let Ok(dir) = std::env::var("NIGHTSKY_SHOTS") else { return };
    // SAFETY: COM for this test thread, for writing the pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let dir = std::path::PathBuf::from(dir);
    let theme = Arc::new(nightsky_theme::resolve_for("ghost", &[], nightsky_theme::Mode::Dark).0);
    let (w, h) = (CANVAS.0 as u32, CANVAS.1 as u32);
    let mut stage = crate::island::gfx::Offscreen::new(w, h, 1.0).unwrap();
    stage.set_theme(theme.clone());
    let note = |id: u32, app: &str, title: &str| nightsky_win::system::Note { id, app: app.into(), app_id: String::new(), title: title.into(), text: "Something happened a moment ago".into(), ..Default::default() };
    let status = DockStatus { notes: Some(vec![note(1, "Slack", "New message"), note(2, "Outlook", "Meeting at 3")]), ..DockStatus::default() };
    let seen = Seen { status: &status, tray: &[], item: None };
    let mut shoot = |panel: &mut Panel, name: &str| {
        let pixels = stage.render(|g| panel.draw(g, &seen, CANVAS.0, &|_| None)).unwrap();
        nightsky_win::image::save_png(&dir.join(name), &pixels, w, h).unwrap();
    };
    let mut panel = Panel::new();
    panel.set_room(600.0);
    panel.open_it(PanelKind::Calendar, CANVAS.0 / 2.0);
    settle(&mut panel);
    shoot(&mut panel, "calendar.png");
    // Hovering a day, on the next month.
    panel.activate(Hit::CalStep(1), Button::Left);
    panel.pointer = Some((CANVAS.0 / 2.0, CANVAS.1 - 300.0));
    settle(&mut panel);
    shoot(&mut panel, "calendar-next.png");
    panel.activate(Hit::CalZoom, Button::Left);
    settle(&mut panel);
    shoot(&mut panel, "calendar-months.png");
    panel.activate(Hit::CalZoom, Button::Left);
    settle(&mut panel);
    shoot(&mut panel, "calendar-years.png");
    // Halfway through a month's slide.
    panel.activate(Hit::CalToday, Button::Left);
    settle(&mut panel);
    panel.calendar.step(1);
    for _ in 0..6 {
        panel.step(1.0 / 120.0);
    }
    shoot(&mut panel, "calendar-sliding.png");

    // The Desktops panel.
    let desk_status = DockStatus { desks: crate::island::dock::Desks { ids: vec![1, 2, 3], names: vec!["Desktop 1".into(), "Work".into(), "Games".into()], named: vec![false, true, true], apps: vec![vec![], vec![], vec![]], windows: vec![3, 0, 1], current: 0, full: true }, ..DockStatus::default() };
    let desk_seen = Seen { status: &desk_status, tray: &[], item: None };
    let mut desks = Panel::new();
    desks.set_room(600.0);
    desks.open_it(PanelKind::Desktops, CANVAS.0 / 2.0);
    settle(&mut desks);
    let mut shot = stage.render(|g| desks.draw(g, &desk_seen, CANVAS.0, &|_| None)).unwrap();
    nightsky_win::image::save_png(&dir.join("desktops.png"), &shot, w, h).unwrap();
    desks.activate(Hit::DeskRename(2), Button::Left);
    desks.typed('C');
    desks.activate(Hit::DeskClose(1), Button::Left);
    settle(&mut desks);
    shot = stage.render(|g| desks.draw(g, &desk_seen, CANVAS.0, &|_| None)).unwrap();
    nightsky_win::image::save_png(&dir.join("desktops-renaming.png"), &shot, w, h).unwrap();

    // The bar, with an app in front, one asking for attention, and the pointer on one.
    let (bw, bh) = (1200u32, (crate::island::dock::HEAD + 72.0) as u32);
    let mut bar = crate::island::gfx::Offscreen::new(bw, bh, 1.0).unwrap();
    bar.set_theme(theme);
    let item = |key: &str, active: bool, flashing: bool, windows: usize| DockItem { key: key.into(), name: key.into(), icon: String::new(), windows: (0..windows).map(|i| (i as isize + 1, String::new())).collect(), active, pinned: true, flashing, progress: None, elsewhere: false };
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![item("Files", false, false, 1), item("Browser", true, false, 2), item("Chat", false, true, 1), item("Music", false, false, 0)]));
    dock.apply(DockShow::Desktops(desk_status.desks.clone()));
    for _ in 0..240 {
        dock.step(1.0 / 120.0);
    }
    let mut pixels = bar.render(|g| dock.draw(g, &mut |_, _| None)).unwrap();
    nightsky_win::image::save_png(&dir.join("bar.png"), &pixels, bw, bh).unwrap();
    dock.set_pointer(Some((560.0, bh as f32 - 25.0)), bw as f32);
    for _ in 0..240 {
        dock.step(1.0 / 120.0);
    }
    pixels = bar.render(|g| dock.draw(g, &mut |_, _| None)).unwrap();
    nightsky_win::image::save_png(&dir.join("bar-hover.png"), &pixels, bw, bh).unwrap();
}

/// The wallpaper's menu: what it offers, and how tall it is with your sets.
#[test]
fn the_wallpapers_menu_offers_its_actions_and_your_sets() {
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Wallpaper, 900.0);
    let plain = DockStatus::default();
    let height = |panel: &Panel, s: &DockStatus| panel.size(&Seen { status: s, tray: &[], item: None }).1;
    assert_eq!(height(&panel, &plain), WALL_ROWS as f32 * ROW + 24.0 + PADDING, "no sets: no SETS");
    let sets = WallMenu { sets: (1..=9).map(|i| format!("Set {i}")).collect(), set: "set 2".into(), ..WallMenu::default() };
    let with = DockStatus { wall: sets.clone(), ..DockStatus::default() };
    assert_eq!(height(&panel, &with) - height(&panel, &plain), 22.0 + WALL_SETS as f32 * ROW, "a few at most");
    assert_eq!(wall_sets(&sets)[1], ("Set 2", true), "the one in use, whatever its case");
    let words = |w: &WallMenu| wall_rows(w).iter().map(|r| r.1).collect::<Vec<_>>();
    let does = |w: &WallMenu| -> Vec<String> {
        wall_rows(w)
            .into_iter()
            .map(|r| match r.3 {
                Hit::Do(DockCommand::Wallpaper(a, _)) => a,
                Hit::Do(DockCommand::WallpaperShow) => "show".into(),
                _ => panic!("a row that does nothing"),
            })
            .collect()
    };
    let picture = WallMenu { key: "C:\\pictures\\sea.jpg".into(), ..WallMenu::default() };
    assert_eq!(does(&picture), ["wallpaper:pick", "wallpaper:next", "wallpaper:previous", "wallpaper:folder", "wallpaper:shuffle", "wallpaper:keep", "wallpaper:never", "show"]);
    assert!(words(&picture).contains(&"Pause rotation") && words(&picture).contains(&"Show in folder"));
    let kept = WallMenu { key: "we:123".into(), kept: true, ..WallMenu::default() };
    assert!(words(&kept).contains(&"Resume rotation") && words(&kept).contains(&"Show in Workshop"));
}

/// Pictures of the wallpaper's part and menu, in each look asked for
/// (NIGHTSKY_SHOTS: where to; NIGHTSKY_SHOT_THEMES: themes, else ghost).
#[test]
fn draws_the_wallpapers_part_and_menu_for_a_look() {
    let Ok(dir) = std::env::var("NIGHTSKY_SHOTS") else { return };
    // SAFETY: COM for this test thread, for writing the pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let dir = std::path::PathBuf::from(dir);
    let themes = std::env::var("NIGHTSKY_SHOT_THEMES").unwrap_or_else(|_| "ghost".into());
    // A wallpaper of sorts: a dusk gradient, 16:10.
    let (tw, th) = (160u32, 100u32);
    let thumb: Vec<u8> = (0..th).flat_map(|y| (0..tw).flat_map(move |x| [(60 + x / 2) as u8, (40 + y) as u8, (120 + y / 2) as u8, 255])).collect();
    let wall = WallMenu { thumb: "thumb".into(), name: "Dusk over the bay".into(), key: "we:2001".into(), sets: vec!["Calm".into(), "Work".into(), "Night".into()], set: "Work".into(), kept: false };
    let status = DockStatus { wall, ..DockStatus::default() };
    let seen = Seen { status: &status, tray: &[], item: None };
    for name in themes.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        for mode in [nightsky_theme::Mode::Dark, nightsky_theme::Mode::Light] {
            let tag = format!("{name}-{}", if mode == nightsky_theme::Mode::Dark { "dark" } else { "light" });
            let theme = Arc::new(nightsky_theme::resolve_for(name, &[], mode).0);
            let (w, h) = (CANVAS.0 as u32, CANVAS.1 as u32);
            let mut stage = crate::island::gfx::Offscreen::new(w, h, 1.0).unwrap();
            stage.set_theme(theme.clone());
            let mut panel = Panel::new();
            panel.set_room(700.0);
            panel.open_it(PanelKind::Wallpaper, CANVAS.0 / 2.0);
            settle(&mut panel);
            let pixels = stage.render(|g| panel.draw(g, &seen, CANVAS.0, &|_| None)).unwrap();
            nightsky_win::image::save_png(&dir.join(format!("wallpaper-menu-{tag}.png")), &pixels, w, h).unwrap();
            let (bw, bh) = (900u32, (crate::island::dock::HEAD + 72.0) as u32);
            let mut bar = crate::island::gfx::Offscreen::new(bw, bh, 1.0).unwrap();
            bar.set_theme(theme);
            let item = |key: &str| DockItem { key: key.into(), name: key.into(), icon: String::new(), windows: vec![(1, String::new())], active: false, pinned: true, flashing: false, progress: None, elsewhere: false };
            let mut dock = Dock::new();
            dock.apply(DockShow::Items(vec![item("Files"), item("Browser")]));
            dock.apply(DockShow::Status(Box::new(status.clone())));
            for _ in 0..240 {
                dock.step(1.0 / 120.0);
            }
            let thumb = &thumb;
            let pixels = bar.render(|g| dock.draw(g, &mut |g, key| if key == "thumb" { g.bitmap(thumb, tw, th).map(|b| (b, tw, th, 1.0)) } else { None })).unwrap();
            nightsky_win::image::save_png(&dir.join(format!("wallpaper-bar-{tag}.png")), &pixels, bw, bh).unwrap();
        }
    }
}
