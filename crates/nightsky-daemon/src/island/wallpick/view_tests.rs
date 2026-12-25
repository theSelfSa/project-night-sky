use super::super::super::gfx;
use super::*;

#[test]
fn what_is_kept_goes_once_and_nothing_waits_after() {
    let t = Instant::now();
    let (until, go) = keeps(None, true, true, t);
    assert_eq!((until, go), (Some(t + KEEP_FOR), false));
    assert_eq!(keeps(until, true, true, t + KEEP_FOR / 2), (until, false), "its time stays the same");
    assert_eq!(keeps(until, true, true, t + KEEP_FOR), (None, true));
    assert_eq!(keeps(None, true, false, t + KEEP_FOR * 2), (None, true), "a closed picker has no time to wake at");
    assert_eq!(keeps(until, false, true, t), (None, false), "open again: it stays");
}

#[test]
fn the_keyboard_goes_back_to_an_app_never_the_desktop_or_our_tool_windows() {
    assert!(worth_returning("Chrome_WidgetWin_1", false, false));
    // An app's own tool window (a palette) still gets it back.
    assert!(worth_returning("SomePalette", false, true));
    // Project Night Sky's Settings is a window of another program: it does too.
    assert!(worth_returning("Tauri Window", false, false));
    for desk in ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"] {
        assert!(!worth_returning(desk, false, false), "{desk}");
    }
    // None of the picker's own three windows.
    for own in ["NightSky-wallpick", "NightSky-wallpick-key", "NightSky-wallpick-back"] {
        assert!(!worth_returning(own, true, true), "{own}");
        assert!(!worth_returning(own, true, false), "{own}: even if it weren't a tool window");
    }
    // The wheel or the island that opened it.
    assert!(!worth_returning("NightSky-island", true, true));
}

/// A picture of a sky at `hue` (0 to 1) with a sun, `w` × `h`, premultiplied BGRA.
fn sky(hue: f32, w: u32, h: u32) -> Arc<Art> {
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    let rgb = |t: f32| {
        let h6 = (hue * 6.0).rem_euclid(6.0);
        let x = 1.0 - (h6 % 2.0 - 1.0).abs();
        let (r, g, b) = match h6 as u32 {
            0 => (1.0, x, 0.0),
            1 => (x, 1.0, 0.0),
            2 => (0.0, 1.0, x),
            3 => (0.0, x, 1.0),
            4 => (x, 0.0, 1.0),
            _ => (1.0, 0.0, x),
        };
        let k = 0.35 + 0.55 * t;
        ((r * k * 255.0) as u8, (g * k * 255.0) as u8, (b * k * 255.0) as u8)
    };
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let sun = ((fx - 0.3).powi(2) + (fy - 0.35).powi(2)).sqrt() < 0.09;
            let ground = fy > 0.7;
            let (r, g, b) = if sun { (255, 236, 180) } else if ground { (30, 40, 46) } else { rgb(1.0 - fy) };
            pixels.extend_from_slice(&[b, g, r, 255]);
        }
    }
    Arc::new(Art { pixels, width: w, height: h })
}

/// A picker open in `style` on `off`'s screen with `items`, every
/// picture `pictures(i)` already decoded, focus at `focus`.
fn staged(off: &gfx::Offscreen, theme: &Arc<Theme>, style: Style, items: &[Item], focus: usize, pictures: impl Fn(usize) -> Arc<Art>) -> WallPick {
    let (tx, _rx) = std::sync::mpsc::channel();
    let island = Island { tx, hwnd: Arc::default(), enabled: Arc::new(std::sync::atomic::AtomicBool::new(true)), media: Arc::default(), dock: Arc::default(), start: Arc::default(), wall: Arc::default(), menu: Arc::default(), board: Arc::default(), lasting: Arc::default(), overview: Arc::default() };
    let g = off.gfx();
    let (w, h, scale) = (g.width, g.height, g.scale);
    let mut p = WallPick::new(island, theme.clone());
    p.at = (0, 0, w as i32, h as i32);
    p.scale = scale;
    p.style = style;
    p.open = true;
    p.transitions = vec![Effect::Skwd("fade"), Effect::Skwd("iris")];
    p.stage.open(style, (w as f32 / scale, h as f32 / scale), scale);
    p.pick = Pick::new(items.to_vec(), None, 2, p.transitions.clone(), HashSet::new());
    p.keys = items.iter().map(|i| stage::key_of(i.picture())).collect();
    for (i, it) in items.iter().enumerate() {
        let art = pictures(i);
        p.thumbs.insert(it.path.clone(), Some(Picture::new(art.clone())));
        p.stage.picture(p.keys[i], art);
    }
    for _ in 0..focus {
        p.pick.input(Input::Turn(1), 100.0);
    }
    p.sync_stage();
    p.appear.snap(1.0);
    p.clock = Instant::now() - Duration::from_secs(101);
    p
}

/// Frames on until nothing moves (at most `most` of them, 60 a second).
fn settle(p: &mut WallPick, off: &mut gfx::Offscreen, most: usize) {
    for _ in 0..most {
        p.stage.tick(1.0 / 60.0);
        off.finish(|g| p.draw(g)).expect("a frame");
        if !p.stage.moving() {
            break;
        }
    }
}

/// The scene ticked on until it rests (at most 4 s of it): where the
/// cards stand, nothing drawn.
fn settle_layout(p: &mut WallPick) {
    for _ in 0..240 {
        p.stage.tick(1.0 / 60.0);
        if !p.stage.animating() {
            break;
        }
    }
    p.stage.tick(1.0 / 60.0);
}

fn slug(style: Style) -> String {
    style.label().to_lowercase().replace(' ', "-")
}

/// Frames of each picker style, off screen, for review by eye:
/// `NIGHTSKY_WALL_PICKER=<dir>` (and `NIGHTSKY_WALL_THEME=<id>`,
/// `NIGHTSKY_WALL_ONLY=<name>,<name>`, `NIGHTSKY_WALL_WARP=1`).
#[test]
#[ignore = "writes pictures for review"]
fn picker_frames() {
    let Some(dir) = std::env::var_os("NIGHTSKY_WALL_PICKER").map(std::path::PathBuf::from) else { return };
    // SAFETY: COM for this test thread (the PNG encoder).
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let _ = std::fs::create_dir_all(&dir);
    let id = std::env::var("NIGHTSKY_WALL_THEME").unwrap_or_else(|_| "graphite".into());
    let mode = if std::env::var("NIGHTSKY_WALL_MODE").is_ok_and(|m| m == "light") { nightsky_theme::Mode::Light } else { nightsky_theme::Mode::Dark };
    let theme = Arc::new(nightsky_theme::resolve_for(&id, &[], mode).0);
    let (w, h, scale) = (2560u32, 1600u32, 1.5f32);
    let make = if std::env::var_os("NIGHTSKY_WALL_WARP").is_some() { gfx::Offscreen::for_motion } else { gfx::Offscreen::on_card };
    let mut off = make(w, h, scale).expect("off screen");
    off.set_theme(theme.clone());
    let names = ["Dawn coast", "Red dunes", "Forest", "Lagoon", "Glacier", "Night city", "Meadow", "Canyon", "Aurora", "Harbour", "Orchard", "Tundra"];
    // Twelve names, then again with numbers: forty, for the grids' rows
    // (NIGHTSKY_WALL_COUNT: another number).
    let count = std::env::var("NIGHTSKY_WALL_COUNT").ok().and_then(|n| n.parse().ok()).unwrap_or(40usize);
    let items: Vec<Item> = (0..count.max(7))
        .map(|i| {
            let n = if i < 12 { names[i].to_string() } else { format!("{} {}", names[i % 12], i / 12 + 1) };
            let source = if i == 6 { super::super::pick::Source::Engine } else { super::super::pick::Source::Folders };
            Item { path: format!("T:\\walls\\{i}.jpg"), name: n, folder: "Test".into(), colour: None, modified: 0, source, thumb: None, plays: None }
        })
        .collect();
    let only: Vec<String> = std::env::var("NIGHTSKY_WALL_ONLY").map(|s| s.split(',').map(str::to_string).collect()).unwrap_or_default();
    // Every style still, then moving a card on, then the other states.
    let mut frames: Vec<(String, Style)> = Style::ALL.iter().flat_map(|&s| [(slug(s), s), (format!("{}-moving", slug(s)), s)]).collect();
    for extra in ["opening", "peek", "search", "menu", "drag", "mini", "missing", "empty", "closing", "page"] {
        frames.push((extra.to_string(), Style::Slant));
    }
    let screens = vec![nightsky_win::wallpaper::Monitor { id: "A".into(), rect: (0, 0, 2560, 1600) }, nightsky_win::wallpaper::Monitor { id: "B".into(), rect: (2560, 300, 1920, 1080) }];
    for (name, style) in frames {
        if !only.is_empty() && !only.iter().any(|o| name.starts_with(o.as_str())) {
            continue;
        }
        let list: &[Item] = if name == "empty" { &[] } else { &items[..count] };
        let mut p = staged(&off, &theme, style, list, 5.min(list.len().saturating_sub(1)), |i| sky((i % 12) as f32 / 12.0 + (i / 12) as f32 * 0.03, 384, 240));
        p.current = Some(items[3].path.clone());
        p.screens = screens.clone();
        p.my_screen = Some(0);
        let favourite = items[5].path.clone();
        p.pick.input(Input::Key { vk: 0x46, ctrl: false, shift: false }, 100.0);
        if p.pick.is_favourite(&favourite) {
            p.favourites.insert(favourite);
        }
        p.staged.clear();
        p.sync_stage();
        p.colours.insert(items[3].path.clone(), 0x3060A0);
        p.sync_primary();
        if name == "missing" {
            // Pictures not decoded yet: their cards show their colours.
            p.stage.release();
            p.stage.open(style, (w as f32 / scale, h as f32 / scale), scale);
            p.staged.clear();
            p.sync_stage();
        }
        if name == "opening" {
            // 67 ms into the fade in.
            p.appear.snap(0.0);
            p.appear.to(1.0);
            for _ in 0..4 {
                p.appear.step(1.0 / 60.0);
                p.stage.tick(1.0 / 60.0);
                off.finish(|g| p.draw(g)).expect("a frame");
            }
        } else {
            settle(&mut p, &mut off, 240);
        }
        if name.ends_with("-moving") {
            p.pick.input(Input::Turn(1), 101.0);
            p.sync_stage();
            for _ in 0..5 {
                p.stage.tick(1.0 / 60.0);
                off.finish(|g| p.draw(g)).expect("a frame");
            }
        }
        match name.as_str() {
            "peek" => {
                p.peek.snap(0.5);
            }
            "search" => {
                for c in "or".chars() {
                    p.pick.input(Input::Char(c), 101.0);
                }
                p.sync_stage();
                settle(&mut p, &mut off, 240);
            }
            "menu" => {
                let i = p.pick.shown()[p.pick.focus()];
                p.pick.input(Input::RightClick(Some(i)), 101.0);
                p.pick.input(Input::Turn(1), 101.0);
            }
            "drag" => {
                p.dragging = Some(2);
                p.monitors = p.map_rects();
                p.pointer = Some((p.monitors[1].0 + 40.0, p.monitors[1].1 + 30.0));
            }
            "mini" => {
                let i = p.pick.shown()[p.pick.focus()];
                p.mini = Some(Mini { item: i, id: Some(1) });
                p.stage.play(p.keys[i], &sky(0.9, 560, 350));
            }
            "page" => {
                let said = p.pick.input(Input::Key { vk: 0x45, ctrl: false, shift: false }, 50.0);
                p.heard(said);
                p.pick.fill_page(Some(Effect::Skwd("sand-galaxy")), Some(crate::wall::fit::Fit::Centre), true);
                p.pick.input(Input::Turn(1), 50.1);
            }
            // 67 ms into the fade out.
            "closing" => {
                p.appear.to(0.0);
                for _ in 0..4 {
                    p.appear.step(1.0 / 60.0);
                    p.stage.tick(1.0 / 60.0);
                    off.finish(|g| p.draw(g)).expect("a frame");
                }
            }
            _ => {}
        }
        let pixels = off.render(|g| p.draw(g)).expect("a frame");
        // The cards window is clear: over a made-up wallpaper, as the
        // backdrop shows the real one.
        let wall = sky(0.55, w, h);
        let pixels = over(&pixels, &wall.pixels);
        nightsky_win::image::save_png(&dir.join(format!("{name}.png")), &pixels, w, h).expect("saved");
    }
}

impl WallPick {
    /// The primary the cards are bordered in now.
    fn stage_outline(&self) -> u32 {
        self.stage.outline_rgb()
    }
}

/// Every style lays its cards out on the screen, the focus large enough
/// to see and near the middle, with one card, two, three or many.
#[test]
fn every_style_lays_out_any_number_of_cards() {
    // SAFETY: COM for this test thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let theme = Arc::new(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0);
    let mut off = gfx::Offscreen::new(800, 500, 1.0).expect("off screen");
    off.set_theme(theme.clone());
    let mut wrong = Vec::new();
    let only: Vec<String> = std::env::var("NIGHTSKY_WALL_ONLY").map(|s| s.split(',').map(str::to_string).collect()).unwrap_or_default();
    for style in Style::ALL.into_iter().filter(|s| only.is_empty() || only.iter().any(|o| *o == slug(*s))) {
        for (count, late, switched) in [(1usize, false, false), (2, false, false), (3, false, false), (60, false, false), (3, true, false), (60, true, false), (3, false, true), (60, false, true)] {
            let items: Vec<Item> = (0..count).map(|i| Item { path: format!("T:\\walls\\{i}.jpg"), name: format!("Picture {i:02}"), folder: "Test".into(), colour: None, modified: 0, source: super::super::pick::Source::Folders, thumb: None, plays: None }).collect();
            let pictures = |i: usize| sky(i as f32 / 7.0, 96, 60);
            let mut p = if late {
                // As on the screen: open with nothing, the list comes after.
                let mut p = staged(&off, &theme, style, &[], 0, pictures);
                settle_layout(&mut p);
                p.items(items.clone());
                for (i, it) in items.iter().enumerate() {
                    p.thumbs.insert(it.path.clone(), Some(Picture::new(pictures(i))));
                    p.stage.picture(p.keys[i], pictures(i));
                }
                p
            } else if switched {
                // As S does: open in another style, then switch to this one.
                let mut p = staged(&off, &theme, if style == Style::Slant { Style::Strip } else { Style::Slant }, &items, count / 2, pictures);
                settle_layout(&mut p);
                p.style = style;
                p.stage.set_style(style);
                p
            } else {
                staged(&off, &theme, style, &items, count / 2, pictures)
            };
            let count_said = if late { format!("{count}, listed late") } else if switched { format!("{count}, switched to") } else { count.to_string() };
            let count_said = count_said.as_str();
            settle_layout(&mut p);
            let f = p.stage.frame();
            let place = p.pick.focus();
            let Some(c) = f.hits.iter().find(|h| h.index == place).copied() else {
                wrong.push(format!("{} with {count_said}: the focus isn't drawn", style.label()));
                continue;
            };
            let (w, h) = (800.0, 500.0);
            if c.hw * 2.0 < w * 0.08 || c.hh * 2.0 < h * 0.08 {
                wrong.push(format!("{} with {count_said}: the focus is tiny ({:.0} × {:.0})", style.label(), c.hw * 2.0, c.hh * 2.0));
            }
            if !(0.0..w).contains(&c.cx) || !(0.0..h).contains(&c.cy) {
                wrong.push(format!("{} with {count_said}: the focus is off the screen at ({:.0}, {:.0})", style.label(), c.cx, c.cy));
            }
            // A few cards stand in the middle (with many, a first card
            // focused may be at a row's start or a grid's top left).
            let (l, r) = f.hits.iter().fold((f32::MAX, f32::MIN), |(l, r), k| (l.min(k.cx - k.hw), r.max(k.cx + k.hw)));
            let (t, b) = f.hits.iter().fold((f32::MAX, f32::MIN), |(t, b), k| (t.min(k.cy - k.hh), b.max(k.cy + k.hh)));
            let (mx, my) = (((l + r) * 0.5).clamp(-w, 2.0 * w), ((t + b) * 0.5).clamp(-h, 2.0 * h));
            if count <= 3 && ((mx - w * 0.5).abs() > w * 0.2 || (my - h * 0.5).abs() > h * 0.25) {
                wrong.push(format!("{} with {count_said}: the cards stand off to a side, their middle at ({mx:.0}, {my:.0})", style.label()));
            }
            let seen = f.hits.iter().filter(|k| k.cx + k.hw > 0.0 && k.cx - k.hw < w && k.cy + k.hh > 0.0 && k.cy - k.hh < h).count();
            if seen < count.min(3) {
                wrong.push(format!("{} with {count_said}: only {seen} cards on the screen", style.label()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Opened on the wallpaper in use though its list comes second, the cards
/// coming in with the first list and not before; closed and opened again
/// while it fades, every card still missing its picture asks again.
#[test]
fn it_opens_on_the_one_in_use_and_asks_again_for_pictures_it_let_go() {
    // SAFETY: COM for this test thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let theme = Arc::new(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0);
    let off = gfx::Offscreen::new(800, 500, 1.0).expect("off screen");
    let make = |path: String, source| Item { name: path.clone(), path, folder: "Test".into(), colour: Some(0x406080), modified: 0, source, thumb: None, plays: None };
    let files: Vec<Item> = (0..9).map(|i| make(format!("T:\\walls\\{i}.jpg"), super::super::pick::Source::Folders)).collect();
    let mut all = files.clone();
    all.extend((0..6).map(|i| make(format!("we:{i}"), super::super::pick::Source::Engine)));
    let mut p = staged(&off, &theme, Style::Slant, &[], 0, |_| sky(0.5, 96, 60));
    p.current = Some("we:4".into());
    p.cards_in.snap(0.0);
    p.show(WallShow::Sets { sets: Vec::new(), hidden: Vec::new(), ticked: Vec::new() });
    assert_eq!(p.cards_in.target, 0.0, "nothing to show yet");
    p.show(WallShow::Items(files));
    assert_eq!(p.cards_in.target, 1.0);
    p.show(WallShow::Items(all));
    assert_eq!(p.pick.focused().unwrap().path, "we:4");
    settle_layout(&mut p);
    assert_eq!(p.stage.hits().first().map(|h| h.index), Some(p.pick.focus()), "its card in front");
    p.want_thumbs();
    assert!(p.thumbs.values().any(Option::is_none), "asked for");
    p.forget_waiting();
    assert!(p.thumbs.values().all(Option::is_some), "and to be asked for again");
}

/// Coverflow reads as one with few cards as with many: the focus facing
/// you, the largest by far, the others turned in toward it.
#[test]
fn coverflow_faces_you_with_the_focus_and_turns_the_others() {
    // SAFETY: COM for this test thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let theme = Arc::new(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0);
    for (w, h) in [(1707u32, 1067u32), (1920, 1080), (1080, 1920)] {
        let off = gfx::Offscreen::new(w, h, 1.0).expect("off screen");
        for count in [3usize, 9, 60] {
            let items: Vec<Item> = (0..count).map(|i| Item { path: format!("T:\\walls\\{i}.jpg"), name: format!("Picture {i:02}"), folder: "Test".into(), colour: Some(0x406080), modified: 0, source: super::super::pick::Source::Folders, thumb: None, plays: None }).collect();
            for focus in [0, 1, count - 1] {
                let mut p = staged(&off, &theme, Style::Coverflow, &items, focus, |_| sky(0.5, 96, 60));
                settle_layout(&mut p);
                let at = format!("{w}x{h}, {count} cards, focus {focus}");
                let cards = p.stage.hits();
                let tall = |c: &super::super::engine::layout::Hit| {
                    let [tl, tr, br, bl] = c.quad.expect("in perspective");
                    (bl[1] - tl[1], br[1] - tr[1])
                };
                let front = cards.first().unwrap();
                assert_eq!(front.index, focus, "{at}");
                let (l, r) = tall(front);
                assert!((l - r).abs() < 0.5, "{at}: facing you: {l} {r}");
                assert!(front.hw * 2.0 > w as f32 * 0.38 && (front.cx - w as f32 * 0.5).abs() < 1.0, "{at}: large, in the middle: {}", front.hw * 2.0);
                assert!(cards.len() >= count.min(6), "{at}: {}", cards.len());
                for c in &cards[1..] {
                    let (l, r) = tall(c);
                    let (inner, outer) = if c.cx < front.cx { (r, l) } else { (l, r) };
                    assert!(outer > inner * 1.1 && outer < front.hh * 2.0 * 0.95 && c.hw < front.hw * 0.75, "{at}: card {} turned away, smaller: {inner} {outer}, {} of {}", c.index, c.hw, front.hw);
                }
            }
        }
    }
}

/// What lights up is the wallpaper's own colour, and reads on it, for
/// any picture's colour.
#[test]
fn words_on_the_primary_read_for_any_picture() {
    for n in 0..4096u32 {
        let key = ((n >> 8) & 15) * 0x11_0000 + ((n >> 4) & 15) * 0x1100 + (n & 15) * 0x11;
        let p = primary_of(Some(key));
        let c = nightsky_theme::contrast(ON_PRIMARY, p);
        assert!(c >= 7.0, "{key:06x} gives {p:06x}: {c:.1}");
    }
    assert!(nightsky_theme::contrast(ON_PRIMARY, primary_of(None)) >= 7.0);
    assert!(nightsky_theme::contrast(PILL_INK, BOX) >= 7.0);
}

/// Every card on the screen shows its picture in every style, the way
/// the picker really runs: a frame before any list, the folders' list,
/// then the longer one with the other apps' wallpapers, and S round
/// every style twice. A card once up is never dropped by the next style.
#[test]
fn every_visible_card_shows_its_picture_in_every_style() {
    // SAFETY: COM for this test thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let theme = Arc::new(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0);
    let mut off = gfx::Offscreen::new(800, 500, 1.0).expect("off screen");
    off.set_theme(theme.clone());
    let large = sky(0.3, 1280, 800);
    let mut wrong = Vec::new();
    for (first, all) in [(3usize, 9usize), (0, 60), (9, 60)] {
        let list = |n: usize| -> Vec<Item> { (0..n).map(|i| Item { path: format!("T:\\walls\\{i}.jpg"), name: format!("Picture {i:02}"), folder: "Test".into(), colour: Some(0x406080), modified: 0, source: super::super::pick::Source::Folders, thumb: None, plays: None }).collect() };
        let mut p = staged(&off, &theme, Style::Strip, &[], 0, |_| sky(0.5, 96, 60));
        // The loader's answers: every picture the picker asks for comes.
        let run = |p: &mut WallPick, off: &mut gfx::Offscreen| {
            for _ in 0..240 {
                p.stage.tick(1.0 / 60.0);
                for (place, sharp) in p.stage.wants() {
                    let key = p.keys[p.staged[place]];
                    if sharp {
                        p.stage.sharp(key, Some(large.clone()), (1280, 800));
                    } else {
                        p.stage.picture(key, sky(place as f32 / 60.0, 96, 60));
                    }
                }
                if !p.stage.moving() {
                    break;
                }
            }
            off.finish(|g| p.draw(g)).expect("a frame");
            p.stage.tick(1.0 / 60.0);
        };
        run(&mut p, &mut off);
        for n in [first, all] {
            p.items(list(n));
            run(&mut p, &mut off);
        }
        for style in Style::ALL.into_iter().chain(Style::ALL) {
            p.stage.set_style(style);
            run(&mut p, &mut off);
            let soft = p.stage.soft();
            if !soft.is_empty() {
                wrong.push(format!("{} with {first} then {all}: {} large cards soft ({soft:?})", style.label(), soft.len()));
            }
            let bare = p.stage.bare();
            if !bare.is_empty() {
                wrong.push(format!("{} with {first} then {all}: {} cards without their picture ({bare:?})", style.label(), bare.len()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Your Wallpaper Engine library on the cards, drawn off screen at
/// 2560 × 1600 with the pictures the picker loads (an item without a
/// full-size still poses for one first, past the screen's edge).
/// `NIGHTSKY_WALL_YOURS=<folder>` takes the pictures.
#[test]
#[ignore = "live: your own items, drawn off screen"]
fn live_your_items_are_sharp() {
    use crate::wallpaper::{engine, engine_still};
    nightsky_win::window::real_pixels();
    // SAFETY: COM for the thumbnails on this test thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let dir = std::path::PathBuf::from(std::env::var("NIGHTSKY_WALL_YOURS").expect("NIGHTSKY_WALL_YOURS"));
    let install = engine_still::install().expect("Wallpaper Engine");
    let mut items = Vec::new();
    for item in engine::Library::default().refresh(&install) {
        let src = engine_still::Source::of(&item);
        if engine_still::lacks(&src) {
            engine_still::pose(&install, &item, (2560, 1600)).expect("posed");
        }
        let thumb = src.path().map(|p| p.display().to_string());
        items.push(Item { path: format!("we:{}", item.id), name: item.title, folder: "Wallpaper Engine".into(), colour: None, modified: 0, source: super::super::pick::Source::Engine, thumb, plays: None });
    }
    let theme = Arc::new(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0);
    let mut off = gfx::Offscreen::on_card(2560, 1600, 1.5).expect("off screen");
    off.set_theme(theme.clone());
    // First as it runs: the loader's own threads, from nothing decoded.
    let mut p = staged(&off, &theme, Style::Slant, &[], 0, |_| unreachable!("nothing yet"));
    let (tx, rx) = std::sync::mpsc::channel();
    p.island = Island { tx, hwnd: Arc::default(), enabled: Arc::new(std::sync::atomic::AtomicBool::new(true)), media: Arc::default(), dock: Arc::default(), start: Arc::default(), wall: Arc::default(), menu: Arc::default(), board: Arc::default(), lasting: Arc::default(), overview: Arc::default() };
    p.current = items.get(3).map(|i| i.path.clone());
    p.show(WallShow::Items(items.clone()));
    let (began, mut sharp_at, mut slowest) = (Instant::now(), None, 0.0f64);
    while began.elapsed() < Duration::from_millis(2500) {
        let frame = Instant::now();
        while let Ok(m) = rx.try_recv() {
            if let super::super::super::Show::WallPick(w) = m {
                p.show(w);
            }
        }
        p.stage.tick(1.0 / 60.0);
        p.want_thumbs();
        off.finish(|g| p.draw(g)).expect("a frame");
        slowest = slowest.max(frame.elapsed().as_secs_f64() * 1000.0);
        if sharp_at.is_none() && !p.stage.hits().is_empty() && p.stage.soft().is_empty() {
            sharp_at = Some(began.elapsed().as_millis());
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    println!("opened on {:?}: every large card sharp after {sharp_at:?} ms, slowest frame {slowest:.1} ms", p.pick.focused().map(|i| i.name.clone()));
    assert!(sharp_at.is_some());
    for style in [Style::Slant, Style::Strip, Style::Coverflow] {
        for focus in 0..items.len().min(if style == Style::Slant { 9 } else { 1 }) {
            let mut p = staged(&off, &theme, style, &items, focus, |i| {
                let (pixels, width, height) = load::thumb_of(items[i].picture(), load::THUMB_PX).expect("a small picture");
                Arc::new(Art { pixels, width, height })
            });
            let began = Instant::now();
            let mut read = 0;
            for _ in 0..200 {
                p.stage.tick(1.0 / 60.0);
                for (place, sharp) in p.stage.wants() {
                    if sharp {
                        let at = p.staged[place];
                        let (art, own) = load::sharp_of(items[at].picture()).expect("a large picture");
                        p.stage.sharp(p.keys[at], Some(Arc::new(art)), own);
                        read += 1;
                    }
                }
                off.finish(|g| p.draw(g)).expect("a frame");
            }
            println!("{} on {}: {read} read large, {} ms, soft {:?}", style.label(), items[focus].name, began.elapsed().as_millis(), p.stage.soft());
            assert!(p.stage.soft().is_empty());
            let pixels = off.render(|g| p.draw(g)).expect("a frame");
            let wall = sky(0.55, 2560, 1600);
            nightsky_win::image::save_png(&dir.join(format!("{}-{focus}.png", slug(style))), &over(&pixels, &wall.pixels), 2560, 1600).expect("saved");
        }
    }
}

/// Premultiplied `top` over opaque `under`.
fn over(top: &[u8], under: &[u8]) -> Vec<u8> {
    top.chunks_exact(4)
        .zip(under.chunks_exact(4))
        .flat_map(|(t, u)| {
            let a = 255 - u32::from(t[3]);
            [0, 1, 2].map(|k| (u32::from(t[k]) + u32::from(u[k]) * a / 255).min(255) as u8).into_iter().chain([255])
        })
        .collect()
}

/// What a frame of each picker style costs while the focus moves, on the
/// graphics card and in software with every core (the picker's
/// fallback), full screen at
/// 2560 × 1600, and the first frame on open: printed against the
/// budgets (4 ms p90 on the card, 16 ms to open). `cargo test --release
/// --bin nightskyd picker_costs -- --ignored --nocapture`
#[test]
#[ignore = "measures: prints each picker style's frame cost"]
fn picker_costs() {
    // SAFETY: COM for this test thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let theme = Arc::new(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0);
    let (w, h, scale) = (2560u32, 1600u32, 1.5f32);
    let items: Vec<Item> = (0..60).map(|i| Item { path: format!("T:\\walls\\{i}.jpg"), name: format!("Picture {i}"), folder: "Test".into(), colour: None, modified: 0, source: super::super::pick::Source::Folders, thumb: None, plays: None }).collect();
    let pictures: Vec<Arc<Art>> = (0..12).map(|i| sky(i as f32 / 12.0, load::THUMB_PX, load::THUMB_PX * 10 / 16)).collect();
    // The large ones too, as the loader hands them over.
    let large = sky(0.3, 1280, 800);
    let answer = |p: &mut WallPick| {
        for (place, sharp) in p.stage.wants() {
            if sharp {
                p.stage.sharp(p.keys[p.staged[place]], Some(large.clone()), (1280, 800));
            }
        }
    };
    let quantiles = |v: &mut Vec<f64>| -> (f64, f64) {
        v.sort_by(f64::total_cmp);
        (v[v.len() / 2], v[v.len() * 9 / 10])
    };
    let devices: [(&str, fn(u32, u32, f32) -> windows::core::Result<gfx::Offscreen>); 2] = [("card", gfx::Offscreen::on_card), ("warp", gfx::Offscreen::for_motion)];
    println!("{:<12} {:>18} {:>8} {:>18} {:>8}", "style", "card ms (p50/p90)", "open", "warp ms (p50/p90)", "open");
    let only: Vec<String> = std::env::var("NIGHTSKY_WALL_ONLY").map(|s| s.split(',').map(str::to_string).collect()).unwrap_or_default();
    for style in Style::ALL.into_iter().filter(|s| only.is_empty() || only.iter().any(|o| *o == slug(*s))) {
        let mut row = [((0.0, 0.0), 0.0); 2];
        for (k, (_, make)) in devices.iter().enumerate() {
            let mut off = make(w, h, scale).expect("off screen");
            off.set_theme(theme.clone());
            // Three runs, the quietest kept: other work on the machine only adds.
            let mut best = ((f64::MAX, f64::MAX), f64::MAX);
            for _ in 0..3 {
                let mut p = staged(&off, &theme, style, &items, 20, |i| pictures[i % 12].clone());
                // Open: the slower of the first two frames (the pipeline and atlas made, then the first pictures put up).
                let began = Instant::now();
                p.stage.tick(1.0 / 60.0);
                off.finish(|g| p.draw(g)).expect("a frame");
                let first = began.elapsed().as_secs_f64() * 1000.0;
                answer(&mut p);
                let began = Instant::now();
                p.stage.tick(1.0 / 60.0);
                off.finish(|g| p.draw(g)).expect("a frame");
                let open = first.max(began.elapsed().as_secs_f64() * 1000.0);
                if std::env::var_os("NIGHTSKY_WALL_SPLIT").is_some() {
                    eprintln!("  {k} first {first:.2} second {:.2}", began.elapsed().as_secs_f64() * 1000.0);
                }
                for _ in 0..120 {
                    answer(&mut p);
                    settle(&mut p, &mut off, 1);
                }
                // A key held: a card on every eighth frame, 60 frames a second.
                let mut times = Vec::new();
                for f in 0..96 {
                    if f % 8 == 0 {
                        p.pick.input(Input::Turn(1), 100.0);
                        p.sync_stage();
                    }
                    answer(&mut p);
                    let began = Instant::now();
                    p.stage.tick(1.0 / 60.0);
                    off.finish(|g| p.draw(g)).expect("a frame");
                    if f >= 8 {
                        times.push(began.elapsed().as_secs_f64() * 1000.0);
                    }
                }
                let q = quantiles(&mut times);
                if q.0 < best.0.0 {
                    best.0 = q;
                }
                best.1 = best.1.min(open);
            }
            row[k] = best;
        }
        let over = |k: usize| if k == 0 && (row[k].0.1 > 4.0 || row[k].1 > 16.0) { " over" } else { "" };
        println!(
            "{:<12} {:>8.2} / {:>6.2} {:>8.2}{} {:>8.2} / {:>6.2} {:>8.2}",
            slug(style),
            row[0].0.0,
            row[0].0.1,
            row[0].1,
            over(0),
            row[1].0.0,
            row[1].0.1,
            row[1].1
        );
    }
}

/// Not a single frame while nothing moves: once the cards settle the
/// picker asks for none.
#[test]
fn the_picker_says_its_order_and_the_cards_beside_the_focus() {
    // SAFETY: COM for this test thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let theme = Arc::new(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0);
    let off = gfx::Offscreen::new(400, 250, 1.0).expect("off screen");
    let mut items: Vec<Item> = (0..5).map(|i| Item { path: format!("T:\\walls\\{i}.jpg"), name: format!("Picture {i}"), folder: "Test".into(), colour: None, modified: 0, source: super::super::pick::Source::Folders, thumb: None, plays: None }).collect();
    items.push(Item { path: "we:123".into(), name: "Live".into(), folder: "Test".into(), colour: None, modified: 0, source: super::super::pick::Source::Folders, thumb: None, plays: None });
    let mut p = staged(&off, &theme, Style::Strip, &items, 2, |i| sky(i as f32 / 6.0, 96, 60));
    let order = |p: &mut WallPick| p.said().into_iter().rev().find_map(|s| if let WallSaid::Order(o) = s { Some(o) } else { None });
    let said = order(&mut p).expect("the order, as it was first shown");
    let shown: Vec<String> = p.pick.shown().iter().map(|&i| items[i].path.clone()).collect();
    assert_eq!(said, shown, "everything as shown, live items too");
    // A new order is said again; moving the focus alone isn't.
    p.pick.input(Input::Turn(1), 1.0);
    p.sync_stage();
    assert_eq!(order(&mut p), None);
    p.open = true;
    p.told_focus = None;
    let (focus, around) = p.said().into_iter().find_map(|s| if let WallSaid::Focused { path, around } = s { Some((path, around)) } else { None }).expect("the focus told");
    let at = p.pick.focus();
    let path_at = |k: usize| items[p.pick.shown()[k]].path.clone();
    assert_eq!((focus, around), (path_at(at), vec![path_at(at - 1), path_at(at + 1)]), "made ready with one each side");
}

#[test]
fn a_still_picker_draws_nothing() {
    // SAFETY: COM for this test thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let theme = Arc::new(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0);
    let mut off = gfx::Offscreen::new(800, 500, 1.0).expect("off screen");
    off.set_theme(theme.clone());
    let items: Vec<Item> = (0..12).map(|i| Item { path: format!("T:\\walls\\{i}.jpg"), name: format!("Picture {i}"), folder: "Test".into(), colour: None, modified: 0, source: super::super::pick::Source::Folders, thumb: None, plays: None }).collect();
    crate::island::motion::set_feel(nightsky_theme::Motion::Snap, false);
    let mut p = staged(&off, &theme, Style::Slant, &items, 4, |i| sky(i as f32 / 12.0, 96, 60));
    settle(&mut p, &mut off, 600);
    assert!(!p.stage.moving(), "settled");
    p.dirty = false;
    assert!(!p.moving(), "a still picker asks for no frames");
    // A key moves it again, then it goes quiet once more.
    p.pick.input(Input::Turn(1), 100.0);
    p.sync_stage();
    assert!(p.moving());
    settle(&mut p, &mut off, 600);
    p.dirty = false;
    assert!(!p.moving());
    // The card under a point is the item there.
    let hit = p.stage.frame().hits.first().copied().expect("cards were hit-tested");
    assert_eq!(p.item_at((hit.cx, hit.cy)), p.pick.shown().get(hit.index).copied());
}

/// Enter sets the focus and the picker stays open, the selection on the
/// card set and its border in that picture's colour; the same picture
/// again at once isn't set twice; nothing waits for the wall.
#[test]
fn enter_sets_and_the_picker_stays_open() {
    // SAFETY: COM for this test thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let theme = Arc::new(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0);
    let off = gfx::Offscreen::new(400, 250, 1.0).expect("off screen");
    let items: Vec<Item> = (0..6).map(|i| Item { path: format!("T:\\walls\\{i}.jpg"), name: format!("Picture {i}"), folder: "Test".into(), colour: Some(0x204080 + i), modified: 0, source: super::super::pick::Source::Folders, thumb: None, plays: None }).collect();
    let enter = || Input::Key { vk: 0x0D, ctrl: false, shift: false };
    let mut p = staged(&off, &theme, Style::Strip, &items, 2, |i| sky(i as f32 / 6.0, 96, 60));
    let _ = p.said();
    let want = items[p.pick.shown()[p.pick.focus()]].path.clone();
    let said = p.pick.input(enter(), 101.0);
    p.heard(said);
    // A second Enter right behind it, and the knob pressed too.
    let said = p.pick.input(enter(), 101.01);
    p.heard(said);
    let said = p.pick.input(Input::Press, 101.02);
    p.heard(said);
    let out = p.said();
    assert_eq!(out.iter().filter(|s| matches!(s, WallSaid::Set { path, here: true, .. } if *path == want)).count(), 1, "set once: {out:?}");
    assert!(!out.contains(&WallSaid::Closed) && p.is_open() && p.closing.is_none(), "it stays open");
    assert_eq!(p.current.as_deref(), Some(want.as_str()), "the card set is the current one");
    assert_eq!(p.stage_outline(), primary_of(Some(0x204082)), "its colour borders the selection");
    // The wall says the change began: taken at once, nothing held.
    p.show(WallShow::Chosen { id: 7, path: want.clone() });
    assert_eq!(p.said(), vec![WallSaid::Taken(7)]);
    // The next card is set too.
    let said = p.pick.input(Input::Turn(1), 102.0);
    p.heard(said);
    let said = p.pick.input(enter(), 102.1);
    p.heard(said);
    let next = items[p.pick.shown()[p.pick.focus()]].path.clone();
    assert!(p.said().iter().any(|s| matches!(s, WallSaid::Set { path, .. } if *path == next)));
    // With close_after_choosing its transition starts at once, the cards
    // making way.
    let mut p = staged(&off, &theme, Style::Strip, &items, 2, |i| sky(i as f32 / 6.0, 96, 60));
    p.pick = p.pick.clone().closing_after(true);
    let said = p.pick.input(enter(), 101.0);
    p.heard(said);
    let out = p.said();
    let told: Vec<&WallSaid> = out.iter().filter(|s| matches!(s, WallSaid::Set { .. } | WallSaid::Closed)).collect();
    assert!(matches!(told.as_slice(), [WallSaid::Set { here: true, .. }, WallSaid::Closed]), "the change, then that it closed: {out:?}");
    assert!(!p.is_open() && p.closing.is_some() && p.left && p.away.target == 1.0, "the cards go");
    // Toggled while it leaves: it stays closed, and says so.
    let opening = || WallShow::Open(Box::new(super::super::Opening { screen: 0, current: None, style: nightsky_theme::WallPicker::Strip, transitions: vec![Effect::Skwd("fade")], moving: false, close_after: true, hold: None }));
    p.show(opening());
    assert!(!p.is_open() && p.said().contains(&WallSaid::Closed));
    // Your windows stay behind the change while it plays, and only then
    // come back; then it's gone, and nothing is said twice.
    p.away.snap(1.0);
    p.show(WallShow::Changing { seconds: 0.6 });
    let began = Instant::now();
    p.turn(began + Duration::from_millis(500));
    assert!(p.lingers.is_some() && p.appear.target == 1.0, "the change still plays");
    p.turn(began + Duration::from_millis(700));
    assert!(p.lingers.is_none() && p.appear.target == 0.0, "your windows come back");
    p.appear.snap(0.0);
    p.turn(Instant::now());
    assert!(p.said().is_empty());
    assert!(p.closing.is_none() && !p.left, "gone once faded");
}

/// A picker over made-up pictures, settled.
fn filled(off: &mut gfx::Offscreen, style: Style, count: usize, at: usize, view: (u32, u32)) -> (WallPick, Vec<Item>) {
    let theme = Arc::new(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0);
    off.set_theme(theme.clone());
    let items: Vec<Item> = (0..count).map(|i| Item { path: format!("T:\\walls\\{i}.jpg"), name: format!("Picture {i:02}"), folder: "Test".into(), colour: Some(0x406080), modified: 0, source: Source::Folders, thumb: None, plays: None }).collect();
    let mut p = staged(off, &theme, style, &items, at, |i| sky((i % 12) as f32 / 12.0, 384, 240));
    p.at = (0, 0, view.0 as i32, view.1 as i32);
    p.current = Some(items[p.pick.shown()[p.pick.focus()]].path.clone());
    p.pick = p.pick.clone().closing_after(true);
    for _ in 0..3 {
        settle(&mut p, off, 240);
        for (place, sharp) in p.stage.wants() {
            let key = p.keys[p.staged[place]];
            if sharp {
                p.stage.sharp(key, Some(sky((p.staged[place] % 12) as f32 / 12.0, 1280, 800)), (3840, 2400));
            }
        }
    }
    settle(&mut p, off, 240);
    let _ = p.said();
    (p, items)
}

fn held(p: &mut WallPick, id: u32, by: i32, shown: bool) {
    p.open = true;
    p.hold = Some(Hold { held: Held { id, by, engine: true }, by, shows: (!shown).then(|| Instant::now() + Duration::from_secs(9)), opened: Instant::now(), seen: false, up: None });
}

/// In every style the change is asked for at once, and the cards only fade
/// where they stand, none of them moving or growing, gone before the
/// transition is well under way. `NIGHTSKY_WALL_LEAVE=<folder>` keeps the frames.
#[test]
fn the_cards_only_fade_as_the_transition_starts_in_every_style() {
    // SAFETY: COM for this test thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let dir = std::env::var_os("NIGHTSKY_WALL_LEAVE").map(std::path::PathBuf::from);
    crate::island::motion::set_feel(nightsky_theme::Motion::Snap, false);
    let (w, h) = (1280u32, 800u32);
    let mut wrong = Vec::new();
    for style in Style::ALL {
        let mut off = gfx::Offscreen::new(w, h, 1.0).expect("off screen");
        let (mut p, _) = filled(&mut off, style, 40, 5, (w, h));
        held(&mut p, 3, 0, true);
        p.step_by(1);
        settle(&mut p, &mut off, 240);
        let _ = p.said();
        p.let_go();
        let said = p.said();
        if !said.iter().any(|s| matches!(s, WallSaid::Set { .. })) {
            wrong.push(format!("{}: {said:?}", style.label()));
            continue;
        }
        let stood = off.render(|g| p.draw(g)).expect("a frame");
        let mut gone = None;
        for frame in 0..40 {
            let pixels = off.render(|g| p.draw(g)).expect("a frame");
            if let Some(dir) = &dir
                && frame % 4 == 0
            {
                let _ = std::fs::create_dir_all(dir);
                nightsky_win::image::save_png(&dir.join(format!("leave-{}-{frame:02}.png", slug(style))), &over(&pixels, &sky(0.3, w, h).pixels), w, h).expect("saved");
            }
            let shows = pixels.chunks_exact(4).filter(|c| c[3] > 8).count() as f32 / (w * h) as f32;
            // Nothing is drawn where there was nothing, nor more than there was.
            let moved = pixels.chunks_exact(4).zip(stood.chunks_exact(4)).filter(|(now, was)| now[3] > was[3].saturating_add(3)).count();
            if moved > 0 {
                wrong.push(format!("{}: {moved} pixels moved or grew at frame {frame}", style.label()));
            }
            if gone.is_none() && shows < 0.001 {
                gone = Some(frame);
            }
            p.step(1.0 / 60.0);
        }
        if !gone.is_some_and(|f| (3..=14).contains(&f)) {
            wrong.push(format!("{}: gone at frame {gone:?}", style.label()));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A card ticked for the wallpaper changing on its own carries one small
/// round dot, drawn right after its card, in every style; untick and
/// it's gone. `NIGHTSKY_WALL_TICK=<folder>` keeps a frame of each.
#[test]
fn a_ticked_card_shows_one_dot_in_every_style() {
    use crate::island::wallpick::engine::instance::{CIRCLE, HEX, INSTANCE_FLAGS, SHAPE_SHIFT};
    // SAFETY: COM for this test thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let dir = std::env::var_os("NIGHTSKY_WALL_TICK").map(std::path::PathBuf::from);
    crate::island::motion::set_feel(nightsky_theme::Motion::Snap, false);
    let (w, h) = (1280u32, 800u32);
    let dots = |p: &WallPick| p.stage.frame().instances.iter().filter(|i| i.misc[INSTANCE_FLAGS] == HEX | (CIRCLE << SHAPE_SHIFT)).count();
    let mut wrong = Vec::new();
    for style in Style::ALL {
        let mut off = gfx::Offscreen::new(w, h, 1.0).expect("off screen");
        let (mut p, items) = filled(&mut off, style, 40, 12, (w, h));
        held(&mut p, 3, 0, true);
        settle(&mut p, &mut off, 240);
        assert_eq!(dots(&p), 0, "{}: none ticked", style.label());
        let focused = p.pick.focused().unwrap().path.clone();
        // As the everyday thread sends them: the cards keep their places.
        p.show(WallShow::Sets { sets: Vec::new(), hidden: Vec::new(), ticked: vec![focused.to_uppercase()] });
        settle(&mut p, &mut off, 240);
        let n = dots(&p);
        if n != 1 {
            wrong.push(format!("{}: {n} dots", style.label()));
        }
        // Right after its card.
        let frame = p.stage.frame();
        if let Some(at) = frame.instances.iter().position(|i| i.misc[INSTANCE_FLAGS] == HEX | (CIRCLE << SHAPE_SHIFT)) {
            let dot = frame.instances[at];
            let card = frame.instances[at - 1];
            let inside = (dot.rect[0] - card.rect[0]).abs() <= card.rect[2].max(1.0) * 1.5 && (dot.rect[1] - card.rect[1]).abs() <= card.rect[3].max(1.0) * 1.5;
            if !inside && card.misc[INSTANCE_FLAGS] & crate::island::wallpick::engine::instance::PROJECTED == 0 {
                wrong.push(format!("{}: the dot is off its card", style.label()));
            }
        }
        if let Some(dir) = &dir {
            let _ = std::fs::create_dir_all(dir);
            let pixels = off.render(|g| p.draw(g)).expect("a frame");
            nightsky_win::image::save_png(&dir.join(format!("tick-{}.png", slug(style))), &over(&pixels, &sky(0.3, w, h).pixels), w, h).expect("saved");
        }
        p.show(WallShow::Sets { sets: Vec::new(), hidden: Vec::new(), ticked: Vec::new() });
        settle(&mut p, &mut off, 240);
        if dots(&p) != 0 {
            wrong.push(format!("{}: the dot stays", style.label()));
        }
        let _ = items;
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Past the last card is the first, and every style goes on round to it
/// as to the next one: the cards don't run back through the whole list.
/// `NIGHTSKY_WALL_LOOP=<folder>` keeps the frames.
#[test]
fn past_the_last_card_the_first_comes_on_round_in_every_style() {
    // SAFETY: COM for this test thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let dir = std::env::var_os("NIGHTSKY_WALL_LOOP").map(std::path::PathBuf::from);
    crate::island::motion::set_feel(nightsky_theme::Motion::Snap, false);
    let (w, h) = (1280u32, 800u32);
    let on = |c: &crate::island::wallpick::engine::layout::Hit| c.cx + c.hw > 0.0 && c.cx - c.hw < w as f32 && c.cy + c.hh > 0.0 && c.cy - c.hh < h as f32;
    let mut wrong = Vec::new();
    for style in Style::ALL {
        let mut off = gfx::Offscreen::new(w, h, 1.0).expect("off screen");
        let (mut p, _) = filled(&mut off, style, 40, 39, (w, h));
        held(&mut p, 3, 0, true);
        let rest: HashSet<usize> = p.stage.frame().hits.iter().filter(|c| on(c)).map(|c| c.index).collect();
        p.step_by(1);
        let mut seen = HashSet::new();
        for frame in 0..90 {
            p.stage.tick(1.0 / 60.0);
            let pixels = off.render(|g| p.draw(g)).expect("a frame");
            if let Some(dir) = &dir
                && frame % 6 == 0
            {
                let _ = std::fs::create_dir_all(dir);
                nightsky_win::image::save_png(&dir.join(format!("loop-{}-{frame:02}.png", slug(style))), &over(&pixels, &sky(0.3, w, h).pixels), w, h).expect("saved");
            }
            seen.extend(p.stage.frame().hits.iter().filter(|c| on(c)).map(|c| c.index));
        }
        let focus = p.pick.focus();
        // Round the end: what shows on the way is what showed plus the
        // few that come in, never the forty.
        if focus != 0 || seen.len() > rest.len() + 8 {
            wrong.push(format!("{}: focus {focus}, {} shown on the way, {} at rest", style.label(), seen.len(), rest.len()));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Held on Win: the next wallpaper has the focus, each press moves on,
/// round the ends; letting go chooses and says so, and letting go on the
/// wallpaper in use changes nothing.
#[test]
fn held_on_win_each_press_moves_on_and_letting_go_chooses() {
    // SAFETY: COM for this test thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    crate::island::motion::set_feel(nightsky_theme::Motion::Snap, false);
    let mut off = gfx::Offscreen::new(400, 250, 1.0).expect("off screen");
    let sets = |said: &[WallSaid]| -> Vec<String> { said.iter().filter_map(|s| if let WallSaid::Set { path, .. } = s { Some(path.clone()) } else { None }).collect() };
    let (mut p, items) = filled(&mut off, Style::Slant, 5, 4, (400, 250));
    p.pick = p.pick.again(Some(&items[4].path), true, 1, Vec::new(), HashSet::new()).closing_after(true);
    held(&mut p, 1, 1, false);
    p.items(items.clone());
    assert_eq!(p.pick.focused().unwrap().path, items[0].path, "the one after the last is the first");
    p.step_by(1);
    p.step_by(-1);
    p.step_by(1);
    assert_eq!(p.pick.focused().unwrap().path, items[1].path);
    // A quick tap: no cards were shown, so the transition plays, at once.
    p.let_go();
    let said = p.said();
    assert_eq!(sets(&said), vec![items[1].path.clone()]);
    assert!(said.contains(&WallSaid::Over(1)) && !p.is_open());
    // Let go on the wallpaper in use: nothing changes.
    let (mut p, items) = filled(&mut off, Style::Slant, 5, 2, (400, 250));
    held(&mut p, 2, 0, true);
    p.step_by(1);
    p.step_by(-1);
    p.let_go();
    let said = p.said();
    assert!(sets(&said).is_empty() && said.contains(&WallSaid::Over(2)), "{said:?}");
    assert!(p.lingers.is_none() && p.appear.target == 0.0, "only the cards go");
    // Let go before any list: the app goes that many on.
    let (mut p, _) = filled(&mut off, Style::Slant, 5, 2, (400, 250));
    p.pick = Pick::new(Vec::new(), None, 1, Vec::new(), HashSet::new());
    held(&mut p, 3, 1, false);
    p.step_by(1);
    p.let_go();
    let said = p.said();
    assert!(said.contains(&WallSaid::Walk(2)) && said.contains(&WallSaid::Over(3)), "{said:?}");
    // The wallpaper in use isn't in the list: the first one is next.
    p.pick = Pick::new(Vec::new(), Some("T:\\else.jpg"), 1, Vec::new(), HashSet::new());
    p.current = Some("T:\\else.jpg".into());
    held(&mut p, 4, 1, true);
    p.items(items.clone());
    assert_eq!(p.pick.focused().unwrap().path, items[0].path);
}

#[test]
fn the_fade_is_skwds_250_ms_and_the_primary_is_the_pictures_colour_lifted() {
    // Critically damped at 250 ms: most of the way by then, no overshoot.
    let mut s = fade_spring(0.0);
    s.to(1.0);
    let mut most = 0.0f32;
    for _ in 0..15 {
        s.step(1.0 / 60.0);
        most = most.max(s.value);
    }
    assert!(s.value > 0.9 && s.value <= 1.0 + 1e-4, "{}", s.value);
    for _ in 0..60 {
        s.step(1.0 / 60.0);
        most = most.max(s.value);
    }
    assert!(most <= 1.0 + 1e-3 && s.settled(), "no bounce: {most}");
    // A dark blue picture: a light blue border, never the theme's colour.
    let p = primary_of(Some(0x102040));
    let (r, g, b) = ((p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF);
    assert!(b > g && g > r && r > 0x80, "light and blue: {p:06x}");
    // A grey stays grey; nothing known: light grey.
    let q = primary_of(Some(0x303030));
    assert!((q >> 16) & 0xFF == q & 0xFF && q & 0xFF > 0xB0, "{q:06x}");
    assert_eq!(primary_of(None), 0xD8DCE4);
    // The same picture again within a second isn't set twice; later it is.
    let now = Instant::now();
    let last = ("T:\\a.jpg".to_string(), now);
    assert!(once_more(Some(&last), "t:\\A.JPG", now + Duration::from_millis(300)));
    assert!(!once_more(Some(&last), "T:\\b.jpg", now + Duration::from_millis(300)));
    assert!(!once_more(Some(&last), "T:\\a.jpg", now + Duration::from_millis(1100)));
    assert!(!once_more(None, "T:\\a.jpg", now));
}

/// A point on `item`'s card that is surely it: nearest its middle, well
/// inside its edges, with the cards on top of it left out.
fn spot(p: &WallPick, item: usize) -> Option<(f32, f32)> {
    let place = p.staged.iter().position(|&i| i == item)?;
    let c = p.stage.frame().hits.iter().find(|h| h.index == place)?;
    let mut at: Vec<(f32, f32)> = (0..15 * 15).map(|k| (c.cx + c.hw * 2.0 * ((k % 15) as f32 / 14.0 - 0.5) * 0.8, c.cy + c.hh * 2.0 * ((k / 15) as f32 / 14.0 - 0.5) * 0.8)).collect();
    at.sort_by(|a, b| (a.0 - c.cx).hypot(a.1 - c.cy).total_cmp(&(b.0 - c.cx).hypot(b.1 - c.cy)));
    at.into_iter().find(|&(x, y)| [(0.0, 0.0), (6.0, 0.0), (-6.0, 0.0), (0.0, 6.0), (0.0, -6.0)].iter().all(|(dx, dy)| p.item_at((x + dx, y + dy)) == Some(item)))
}

/// The switcher held on Win and let go, on the real screen and the real
/// wallpaper, with four plain test pictures: how much of the screen is
/// each one's colour, 60 times a second or so (64 × 40 points, counted
/// and forgotten; no picture of the screen is kept). The one chosen only
/// ever covers more, with no flash of the old one; and everything is gone soon after. The wallpaper
/// and its history are put back. Hold the screen lock, run from a shell
/// with the real AppData, and set `NIGHTSKY_PICKER_LIVE=1`.
#[test]
#[ignore = "live: opens the switcher full screen and changes the real wallpaper, then puts it back"]
fn live_held_and_let_go() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::channel;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, IsWindowVisible, MSG, PM_REMOVE, PeekMessageW};

    use super::super::super::Show;
    use crate::wall::machine::Taker;
    use crate::wall::{Change, Look, Says, Wall};

    if std::env::var_os("NIGHTSKY_PICKER_LIVE").is_none() {
        return;
    }
    // SAFETY: before any window of this test.
    unsafe {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext};
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let _queue = super::super::super::gfx::dispatcher_queue();
    // SAFETY: COM for the wallpaper object and the thumbnails on this test thread.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    struct PutBack {
        saved: crate::wall::tests::Saved,
        colours: (std::path::PathBuf, Option<Vec<u8>>),
        dir: std::path::PathBuf,
    }
    impl Drop for PutBack {
        fn drop(&mut self) {
            std::thread::sleep(Duration::from_millis(1500));
            let (back, history_back) = self.saved.restore();
            let _ = match &self.colours.1 {
                Some(bytes) => std::fs::write(&self.colours.0, bytes),
                None => std::fs::remove_file(&self.colours.0),
            };
            let _ = std::fs::remove_dir_all(&self.dir);
            println!("restored {back}, history restored {history_back}");
            assert!(back && history_back || std::thread::panicking(), "the user's wallpaper must be back");
        }
    }
    let Some(saved) = crate::wall::tests::Saved::take() else { return };
    let dir = std::env::temp_dir().join(format!("nightsky-held-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let first = saved.picture();
    let colours = (load::colours_file(), std::fs::read(load::colours_file()).ok());
    let put_back = PutBack { saved, colours, dir: dir.clone() };
    let monitors = nightsky_win::wallpaper::monitors();
    let size = (monitors[0].rect.2.max(1), monitors[0].rect.3.max(1));
    const PAINTS: [(&str, [u8; 3], [u8; 3]); 4] = [("Amber", [20, 120, 220], [10, 90, 200]), ("Blue", [200, 90, 20], [160, 60, 10]), ("Green", [40, 160, 40], [20, 120, 20]), ("Red", [30, 30, 200], [20, 20, 160])];
    let items: Vec<Item> = PAINTS
        .iter()
        .map(|(name, a, b)| Item { path: crate::wall::tests::gradient(&dir, &format!("{name}.png"), (size.0 as u32, size.1 as u32), *a, *b), name: name.to_string(), folder: "Live test".into(), colour: None, modified: 1000, source: Source::Folders, thumb: None, plays: None })
        .collect();
    let settings = nightsky_engine::WallpaperSettings { effect: "fade".into(), exact: "never".into(), ..Default::default() };
    let theme = nightsky_theme::by_id("graphite");
    let (says_tx, says) = channel();
    let wall = Wall::start(Look::of(&settings, &theme, false, true), Box::new(move |s| {
        let _ = says_tx.send(s);
    }));
    let (tx, shows) = channel::<Show>();
    let island = Island { tx, hwnd: Arc::default(), enabled: Arc::new(AtomicBool::new(true)), media: Arc::default(), dock: Arc::default(), start: Arc::default(), wall: Arc::default(), menu: Arc::default(), board: Arc::default(), lasting: Arc::default(), overview: Arc::default() };
    let mut p = WallPick::new(island, Arc::new(theme));
    // SAFETY: a plain query.
    let screen = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;

    // How much of the screen is each colour, as a share, with when.
    let began = Instant::now();
    let samples: Arc<std::sync::Mutex<Vec<(f32, [f32; 4])>>> = Arc::default();
    let stop = Arc::new(AtomicBool::new(false));
    let eye = {
        let (samples, stop) = (samples.clone(), stop.clone());
        std::thread::spawn(move || {
            use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, COLORONCOLOR, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt};
            use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
            // SAFETY: GDI on this thread; all of it let go at the end.
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let from = GetDC(None);
                let to = CreateCompatibleDC(Some(from));
                let map = CreateCompatibleBitmap(from, 64, 40);
                let was = SelectObject(to, map.into());
                SetStretchBltMode(to, COLORONCOLOR);
                while !stop.load(Ordering::Relaxed) {
                    let at = began.elapsed().as_secs_f32();
                    let _ = StretchBlt(to, 0, 0, 64, 40, Some(from), 0, 0, size.0, size.1, SRCCOPY);
                    let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: 64, biHeight: -40, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
                    let mut px = [0u8; 64 * 40 * 4];
                    GetDIBits(to, map, 0, 40, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
                    let mut of = [0.0f32; 4];
                    for c in px.chunks_exact(4) {
                        let near = |(_, a, b): &(&str, [u8; 3], [u8; 3])| (0..3).map(|k| (f32::from(c[k]) - (f32::from(a[k]) + f32::from(b[k])) * 0.5).abs()).fold(0.0, f32::max);
                        if let Some(k) = (0..4).find(|&k| near(&PAINTS[k]) < 32.0) {
                            of[k] += 1.0 / 2560.0;
                        }
                    }
                    samples.lock().unwrap().push((at, of));
                    std::thread::sleep(Duration::from_millis(4));
                }
                SelectObject(to, was);
                let _ = DeleteObject(map.into());
                let _ = DeleteDC(to);
                ReleaseDC(None, from);
            }
        })
    };

    let mut current = first;
    let mut last = Instant::now();
    // Runs the picker as the island and the app would, for `ms`, or
    // until it's gone; what was said, with when.
    let mut run = |p: &mut WallPick, ms: u64, current: &mut Option<String>| -> Vec<(f32, String)> {
        let mut log = Vec::new();
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            let mut msg = MSG::default();
            // SAFETY: this thread's own messages, to its own windows.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
            let lingered = p.lingers.is_some();
            p.turn(Instant::now());
            while let Ok(show) = shows.try_recv() {
                if let Show::WallPick(ws) = show {
                    p.show(ws);
                }
            }
            for said in p.said() {
                let at = began.elapsed().as_secs_f32();
                match said {
                    WallSaid::Set { path, effect, screens, here } => {
                        log.push((at, "set".into()));
                        let id = wall.change(Change { path: path.clone(), taker: if here { Taker::Picker } else { Taker::Desktop }, quick: false, at: None, effect, screens });
                        p.show(WallShow::Chosen { id, path });
                    }
                    WallSaid::Taken(id) => wall.taken(id),
                    WallSaid::Focused { path, around } => wall.prepare(std::iter::once(path).chain(around).collect()),
                    WallSaid::Over(id) => log.push((at, format!("over {id}"))),
                    WallSaid::Walk(by) => log.push((at, format!("walk {by}"))),
                    _ => {}
                }
            }
            while let Ok(s) = says.try_recv() {
                let at = began.elapsed().as_secs_f32();
                match s {
                    Says::Started { seconds, .. } => {
                        log.push((at, format!("started, {seconds:.2} s")));
                        p.show(WallShow::Changing { seconds });
                    }
                    Says::Landed { path, .. } => {
                        log.push((at, "landed".into()));
                        *current = Some(path.clone());
                        p.show(WallShow::Landed { path });
                    }
                    Says::Failed { why, .. } => panic!("the wall thread failed: {why}"),
                    _ => {}
                }
            }
            let dt = last.elapsed().as_secs_f32().min(0.05);
            last = Instant::now();
            p.step(dt);
            p.turn(Instant::now());
            if lingered && p.lingers.is_none() {
                log.push((began.elapsed().as_secs_f32(), "windows come back".into()));
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        log
    };
    let mut wrong: Vec<String> = Vec::new();
    let mut id = 0;
    let open = |p: &mut WallPick, id: &mut u32, by: i32, style, current: &Option<String>| {
        *id += 1;
        p.show(WallShow::Open(Box::new(super::super::Opening { screen, current: current.clone(), style, transitions: vec![Effect::Skwd("fade")], moving: false, close_after: true, hold: Some(Held { id: *id, by, engine: true }) })));
        p.show(WallShow::Items(items.clone()));
    };
    // One way of using it: held this long, so many on, then let go.
    let cases: [(&str, u64, i32, nightsky_theme::WallPicker); 6] = [
        ("the first, held", 900, 0, nightsky_theme::WallPicker::Slant),
        ("two on, held", 700, 2, nightsky_theme::WallPicker::Slant),
        ("a quick tap", 60, 0, nightsky_theme::WallPicker::Slant),
        ("held, coverflow", 700, 0, nightsky_theme::WallPicker::Coverflow),
        ("held briefly", 200, 0, nightsky_theme::WallPicker::Hexagons),
        ("a quick tap again", 60, 0, nightsky_theme::WallPicker::Slant),
    ];
    for (what, hold, on, style) in cases {
        open(&mut p, &mut id, 1, style, &current);
        let mut log = run(&mut p, hold, &mut current);
        for _ in 0..on {
            p.step_by(1);
            log.extend(run(&mut p, 180, &mut current));
        }
        let want = p.pick.focused().map(|i| items.iter().position(|k| k.path == i.path).unwrap()).expect("a focus");
        let go = began.elapsed().as_secs_f32();
        p.let_go();
        log.extend(run(&mut p, 2600, &mut current));
        println!("\n{what}: {} (let go at 0 ms)", PAINTS[want].0);
        let ms = |t: f32| ((t - go) * 1000.0).round();
        for (t, l) in &log {
            println!("  {:>6} ms  {l}", ms(*t));
        }
        let back = log.iter().find(|l| l.1 == "windows come back").map_or(f32::MAX, |l| l.0);
        let seen: Vec<(f32, [f32; 4])> = samples.lock().unwrap().iter().filter(|s| s.0 >= go).copied().collect();
        let (mut most, mut line) = (0.0f32, String::new());
        for (t, of) in &seen {
            let now = of[want];
            if (now - most).abs() >= 0.06 && *t <= back + 0.2 {
                line += &format!(" {}:{:.0}%", ms(*t), now * 100.0);
            }
            // (The cards go first: under half, it's those.)
            if *t < back && most > 0.5 && now + 0.06 < most {
                wrong.push(format!("{what}: {:.0}% of the screen at {} ms after {:.0}%", now * 100.0, ms(*t), most * 100.0));
            }
            most = most.max(now);
        }
        println!("  its share of the screen:{line}");
        println!("  {} looks in {} ms", seen.len(), seen.last().map_or(0.0, |s| ms(s.0)));
        if most < 0.9 {
            wrong.push(format!("{what}: it only ever covered {:.0}%", most * 100.0));
        }
        // SAFETY: plain queries.
        let up = [p.hwnd, p.back].into_iter().flatten().any(|h| unsafe { IsWindowVisible(h) }.as_bool());
        if up || p.closing.is_some() {
            wrong.push(format!("{what}: still up after 2.6 s"));
        }
        if current.as_deref() != Some(items[want].path.as_str()) {
            wrong.push(format!("{what}: the wallpaper is {current:?}"));
        }
    }
    // Again while the last one still plays: both changes land, in order.
    open(&mut p, &mut id, 1, nightsky_theme::WallPicker::Slant, &current);
    run(&mut p, 600, &mut current);
    p.let_go();
    let mut log = run(&mut p, 150, &mut current);
    open(&mut p, &mut id, 1, nightsky_theme::WallPicker::Slant, &current);
    log.extend(run(&mut p, 500, &mut current));
    let want = p.pick.focused().map(|i| i.path.clone()).expect("a focus");
    p.let_go();
    log.extend(run(&mut p, 2600, &mut current));
    println!("\nagain while it plays: {log:?}");
    if current.as_ref() != Some(&want) || log.iter().filter(|l| l.1.starts_with("set")).count() != 2 {
        wrong.push(format!("again while it plays: {current:?}"));
    }
    // Esc, and nothing changes.
    open(&mut p, &mut id, 1, nightsky_theme::WallPicker::Slant, &current);
    run(&mut p, 400, &mut current);
    let before = current.clone();
    p.show(WallShow::Close);
    let log = run(&mut p, 900, &mut current);
    if current != before || log.iter().any(|l| l.1.starts_with("set")) || p.closing.is_some() {
        wrong.push("Esc changed something or stayed".into());
    }
    stop.store(true, Ordering::Relaxed);
    eye.join().unwrap();
    drop(p);
    drop(wall);
    drop(put_back);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The real picker from this build, on the real screen, with four test
/// pictures of my own: every control the keys, the mouse and the dial
/// (as the dial's routes reach it) have, checked by what the picker and
/// the wall thread say. Keys and the pointer are posted to the picker's
/// own window, so nothing reaches any other program. The wallpaper,
/// Windows' history, the favourites and the colour file are put back
/// after. Hold the screen lock, run from a shell with the real AppData,
/// and set `NIGHTSKY_PICKER_LIVE=1`.
#[test]
#[ignore = "live: opens the picker full screen and changes the real wallpaper, then puts it back"]
fn live_picker_controls() {
    use std::sync::mpsc::channel;
    use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, PostMessageW, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP};

    use crate::wall::machine::Taker;
    use crate::wall::{Change, Look, Says, Wall};
    use super::super::super::Show;
    use super::super::super::nav::Nav;
    use super::super::pick::{Button, Source};
    use nightsky_theme::WallPicker;

    if std::env::var_os("NIGHTSKY_PICKER_LIVE").is_none() {
        return;
    }
    // As nightskyd's main and the island thread do: real pixels, and the
    // compositor's dispatcher queue on this thread.
    // SAFETY: before any window of this test.
    unsafe {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext};
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let _queue = super::super::super::gfx::dispatcher_queue();
    // SAFETY: COM for the wallpaper object and the thumbnails on this test thread.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    /// Everything the test changes, put back however it ends (a panic too).
    struct PutBack {
        saved: crate::wall::tests::Saved,
        files: Vec<(std::path::PathBuf, Option<Vec<u8>>)>,
        dir: std::path::PathBuf,
    }
    impl Drop for PutBack {
        fn drop(&mut self) {
            // The loader saves the colours as it stops: after that.
            std::thread::sleep(Duration::from_millis(1500));
            let (back, history_back) = self.saved.restore();
            for (file, was) in &self.files {
                match was {
                    Some(bytes) => {
                        let _ = std::fs::write(file, bytes);
                    }
                    None => {
                        let _ = std::fs::remove_file(file);
                    }
                }
            }
            let _ = std::fs::remove_dir_all(&self.dir);
            let files_back = self.files.iter().all(|(f, was)| std::fs::read(f).ok() == *was);
            println!("restored {back}, history restored {history_back}, files put back {files_back}");
            assert!(back && history_back && files_back || std::thread::panicking(), "the user's wallpaper and files must be back");
        }
    }
    let Some(saved) = crate::wall::tests::Saved::take() else { return };
    let keep = |p: std::path::PathBuf| (p.clone(), std::fs::read(&p).ok());
    // Four pictures of my own, each one colour (BGR), the size of the main screen.
    let dir = std::env::temp_dir().join(format!("nightsky-picker-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let current = saved.picture();
    let put_back = PutBack { saved, files: vec![keep(load::favourites_file()), keep(load::colours_file())], dir: dir.clone() };
    let monitors = nightsky_win::wallpaper::monitors();
    let (sw, sh) = (monitors[0].rect.2.max(1) as u32, monitors[0].rect.3.max(1) as u32);
    let pictures: Vec<(&str, String)> = [("Amber", [20, 120, 220], [10, 90, 200]), ("Blue lake", [200, 90, 20], [160, 60, 10]), ("Green hill", [40, 160, 40], [20, 120, 20]), ("Red rock", [30, 30, 200], [20, 20, 160])]
        .iter()
        .map(|(name, a, b)| (*name, crate::wall::tests::gradient(&dir, &format!("{name}.png"), (sw, sh), *a, *b)))
        .collect();
    let items: Vec<Item> = pictures.iter().enumerate().map(|(i, (name, path))| Item { path: path.clone(), name: name.to_string(), folder: "Live test".into(), colour: None, modified: 1000 + i as u64, source: Source::Folders, thumb: None, plays: None }).collect();

    let settings = nightsky_engine::WallpaperSettings { effect: "iris".into(), exact: "never".into(), ..Default::default() };
    let theme = nightsky_theme::by_id("graphite");
    let look = Look::of(&settings, &theme, false, true);
    let (says_tx, says) = channel();
    let wall = Wall::start(look, Box::new(move |s| {
        let _ = says_tx.send(s);
    }));
    let (tx, shows) = channel::<Show>();
    let island = Island { tx, hwnd: Arc::default(), enabled: Arc::new(std::sync::atomic::AtomicBool::new(true)), media: Arc::default(), dock: Arc::default(), start: Arc::default(), wall: Arc::default(), menu: Arc::default(), board: Arc::default(), lasting: Arc::default(), overview: Arc::default() };
    let mut p = WallPick::new(island, Arc::new(theme));
    // SAFETY: a plain query.
    let screen = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
    let transitions = vec![Effect::Skwd("fade"), Effect::Skwd("iris")];
    p.show(WallShow::Open(Box::new(super::super::Opening { screen, current: current.clone(), style: WallPicker::Strip, transitions, moving: false, close_after: false, hold: None })));
    let hwnd = p.hwnd().expect("the picker's window");
    if !p.is_open() {
        let (at, scale) = monitor(screen);
        let (w, h) = (at.2.max(1) as u32, at.3.max(1) as u32);
        println!("not open: at {at:?} scale {scale}; said {:?}", p.said());
        println!("on the card: {:?}", Gfx::on_graphics_card(hwnd, w, h, scale).err());
        println!("shared: {:?}", Gfx::new(hwnd, w, h, scale).err());
        panic!("the picker didn't open");
    }
    p.show(WallShow::Items(items.clone()));

    /// What went by while the picker ran.
    #[derive(Default)]
    struct Seen {
        said: Vec<WallSaid>,
        landed: Vec<String>,
        frames: Vec<(u64, u64)>,
        /// Looks while a full-screen preview is asked for (it plays on
        /// the paper, under the backdrop: the wall's own live check sees it).
        cover_frames: usize,
        full: bool,
        /// Small previews asked for, and previews ended.
        minis: usize,
        ends: usize,
        log: Vec<String>,
    }
    let began = Instant::now();
    let mut seen = Seen::default();
    let mut last = Instant::now();
    // Runs the picker as the island and the app would, for `ms`.
    let mut run = |p: &mut WallPick, seen: &mut Seen, ms: u64| {
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            let mut msg = MSG::default();
            // SAFETY: this thread's own messages, to its own windows.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
            // Another app may take the keyboard back at once: that is no reason to close here.
            WALL_GONE.with(|g| g.set(None));
            p.turn(Instant::now());
            while let Ok(show) = shows.try_recv() {
                if let Show::WallPick(ws) = show {
                    p.show(ws);
                }
            }
            for said in p.said() {
                match &said {
                    WallSaid::Set { path, effect, screens, here } => {
                        let taker = if *here { Taker::Picker } else { Taker::Desktop };
                        let id = wall.change(Change { path: path.clone(), taker, quick: false, at: None, effect: *effect, screens: screens.clone() });
                        if *here {
                            p.show(WallShow::Chosen { id, path: path.clone() });
                        }
                    }
                    WallSaid::Taken(id) => wall.taken(*id),
                    // Made ready as the app would; not part of what is checked.
                    WallSaid::Focused { path, .. } => {
                        wall.prepare(vec![path.clone()]);
                        continue;
                    }
                    WallSaid::Order(_) => continue,
                    WallSaid::Preview(ask) => {
                        seen.full = matches!(ask.place, crate::wall::preview::Place::Screen { .. });
                        seen.minis += usize::from(!seen.full);
                        let id = wall.preview((**ask).clone());
                        p.show(WallShow::Previewing(id));
                    }
                    WallSaid::PreviewEnd | WallSaid::Closed | WallSaid::Over(_) => {
                        seen.full = false;
                        seen.ends += 1;
                        wall.preview_end();
                    }
                    WallSaid::Walk(_) => continue,
                    WallSaid::ShowInFolder(_) | WallSaid::Hide { .. } | WallSaid::AddTo { .. } | WallSaid::Tick { .. } | WallSaid::Cutout { .. } | WallSaid::EditDesk { .. } | WallSaid::Folder { .. } => {}
                }
                if !matches!(said, WallSaid::Preview(_) | WallSaid::PreviewEnd) {
                    seen.log.push(format!("{:6.2} said {said:?}", began.elapsed().as_secs_f32()));
                }
                seen.said.push(said);
            }
            while let Ok(s) = says.try_recv() {
                if !matches!(s, Says::PreviewFrame { .. }) {
                    seen.log.push(format!("{:6.2} says {s:?}", began.elapsed().as_secs_f32()));
                }
                match s {
                    Says::Landed { path, .. } => {
                        seen.landed.push(path.clone());
                        p.show(WallShow::Landed { path });
                    }
                    Says::PreviewFrame { id, pixels, width, height } => {
                        let hash = pixels.iter().step_by(97).fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
                        seen.frames.push((id, hash));
                        p.show(WallShow::PreviewFrame { id, art: Arc::new(Art { pixels, width, height }) });
                    }
                    Says::Failed { why, .. } => panic!("the wall thread failed: {why}"),
                    _ => {}
                }
            }
            if seen.full {
                seen.cover_frames += 1;
            }
            let dt = last.elapsed().as_secs_f32().min(0.05);
            last = Instant::now();
            p.step(dt);
            std::thread::sleep(Duration::from_millis(8));
        }
    };
    let post = |msg: u32, w: usize, l: isize| {
        // SAFETY: a message to the picker's own window.
        let _ = unsafe { PostMessageW(Some(hwnd), msg, WPARAM(w), LPARAM(l)) };
    };
    let key = |vk: u16| post(WM_KEYDOWN, vk as usize, 1);
    let up = |vk: u16| post(WM_KEYUP, vk as usize, 0xC000_0001u32 as isize);
    let ch = |c: char| post(WM_CHAR, c as usize, 1);
    let scale = p.scale;
    let at = |x: f32, y: f32| (((y * scale) as i32 as isize) << 16) | ((x * scale) as i32 as isize & 0xFFFF);
    let card_of = |p: &WallPick, item: usize| spot(p, item);
    let shown = |p: &WallPick| p.pick.shown().iter().map(|&i| p.pick.items()[i].name.clone()).collect::<Vec<_>>();
    let mut report: Vec<(String, bool)> = Vec::new();
    let mut check = |what: &str, ok: bool| {
        println!("{} {what}", if ok { "ok  " } else { "FAIL" });
        report.push((what.to_string(), ok));
    };

    run(&mut p, &mut seen, 1500);
    check("the four pictures are cards, in name order", shown(&p) == ["Amber", "Blue lake", "Green hill", "Red rock"]);

    // Keys.
    key(0x24);
    run(&mut p, &mut seen, 200);
    key(0x27);
    run(&mut p, &mut seen, 200);
    check("Home, then Right: the second card", p.pick.focus() == 1);
    post(WM_MOUSEWHEEL, (-120i16 as u16 as usize) << 16, at(10.0, 10.0));
    run(&mut p, &mut seen, 200);
    check("the wheel moves on", p.pick.focus() == 2);
    for c in "lake".chars() {
        key(c.to_ascii_uppercase() as u16);
        ch(c);
    }
    run(&mut p, &mut seen, 300);
    check("typing searches", shown(&p) == ["Blue lake"] && p.pick.query() == "lake");
    key(0x1B);
    run(&mut p, &mut seen, 200);
    check("Escape clears the search", p.pick.query().is_empty() && shown(&p).len() == 4);
    // The colours come in from the loader.
    let mut red = false;
    for c in "#red".chars() {
        ch(c);
    }
    for _ in 0..40 {
        run(&mut p, &mut seen, 250);
        if shown(&p) == ["Red rock"] {
            red = true;
            break;
        }
    }
    check("#red finds the red picture by its colour", red);
    key(0x1B);
    run(&mut p, &mut seen, 200);

    // T: the next transition, its name shown, played small in the focused card.
    let before = seen.frames.len();
    key(0x54);
    ch('t');
    run(&mut p, &mut seen, 2500);
    let frames: Vec<u64> = seen.frames[before..].iter().map(|f| f.1).collect();
    let distinct = frames.iter().collect::<HashSet<_>>().len();
    check("T changes the transition to Fade, typing nothing", p.pick.transition() == Some(Effect::Skwd("fade")) && p.pick.query().is_empty());
    check(&format!("the focused card plays it small: {} frames, {distinct} different", frames.len()), frames.len() >= 20 && distinct >= 8);
    // Resting the pointer on another card plays that one small.
    let other = p.pick.shown()[(p.pick.focus() + 1) % 4];
    let before = seen.frames.len();
    let (minis, ends) = (seen.minis, seen.ends);
    let (x, y) = card_of(&p, other).unwrap();
    // The pointer moves in from somewhere else: a card lights only on a real move.
    post(WM_MOUSEMOVE, 0, at(12.0, 12.0));
    post(WM_MOUSEMOVE, 0, at(x, y));
    run(&mut p, &mut seen, 1800);
    let mut real = POINT::default();
    // SAFETY: a plain read of where the real pointer is.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut real) };
    check(&format!("resting on a card plays it small ({} frames; card {other}, small {:?}, asked {} ended {}; real pointer at {},{})", seen.frames.len() - before, p.mini.as_ref().map(|m| m.item), seen.minis - minis, seen.ends - ends, real.x, real.y), p.mini.as_ref().is_some_and(|m| m.item == other) && seen.frames.len() - before >= 10);
    post(WM_MOUSEMOVE, 0, at(10.0, 10.0));
    run(&mut p, &mut seen, 300);

    // Space held: the transition plays full screen over the picker; let go, it stops.
    let covers = seen.cover_frames;
    key(0x20);
    run(&mut p, &mut seen, 2500);
    let played = seen.cover_frames - covers;
    up(0x20);
    run(&mut p, &mut seen, 600);
    let after = seen.cover_frames;
    run(&mut p, &mut seen, 400);
    check(&format!("Space held plays it full screen ({played} looks while it plays on the paper) and letting go ends it"), played > 20 && seen.cover_frames == after);
    check("a preview changes nothing", seen.landed.is_empty());

    // F, Tab and O.
    key(0x46);
    ch('f');
    run(&mut p, &mut seen, 200);
    let fav = p.pick.focused().map(|i| i.path.clone()).unwrap_or_default();
    check("F marks a favourite", p.pick.is_favourite(&fav) && load::read_favourites().iter().any(|f| f == &fav));
    key(0x09);
    run(&mut p, &mut seen, 200);
    check("Tab: the favourites, one card", p.pick.source() == Source::Favourites && p.pick.shown().len() == 1);
    key(0x09);
    run(&mut p, &mut seen, 300);
    check("Tab again goes round to everything together", p.pick.source() == Source::All && p.pick.shown().len() == 4);
    key(0x4F);
    ch('o');
    run(&mut p, &mut seen, 300);
    check("O sorts newest first, typing nothing", shown(&p) == ["Red rock", "Green hill", "Blue lake", "Amber"] && p.pick.query().is_empty());
    key(0x41);
    ch('a');
    key(0x32);
    ch('2');
    run(&mut p, &mut seen, 200);
    let one_screen = monitors.len() == 1;
    check("A aims at every screen; 2 only with a second screen", p.pick.target() == if one_screen { Target::All } else { Target::Screen(1) });
    key(0x41);
    ch('a');

    // The menu: a right click on a card, then Show in folder (not opened here).
    let item = p.pick.shown()[p.pick.focus()];
    let (x, y) = card_of(&p, item).unwrap();
    post(WM_MOUSEMOVE, 0, at(x, y));
    post(WM_RBUTTONUP, 0, at(x, y));
    run(&mut p, &mut seen, 300);
    let opened = p.pick.menu().map(|m| m.entries.clone());
    let lines = p.menu_rects();
    let show = opened.as_ref().and_then(|e| e.iter().position(|e| *e == Entry::ShowInFolder));
    if let Some(r) = show.and_then(|i| lines.get(i)) {
        post(WM_LBUTTONDOWN, 1, at(r.0 + 30.0, r.1 + r.3 * 0.5));
        post(WM_LBUTTONUP, 0, at(r.0 + 30.0, r.1 + r.3 * 0.5));
    }
    run(&mut p, &mut seen, 300);
    check(&format!("a right click opens the menu ({opened:?}) and Show in folder asks for it"), opened.is_some() && seen.said.iter().any(|s| matches!(s, WallSaid::ShowInFolder(f) if f == &p.pick.items()[item].path)) && p.pick.menu().is_none());

    // A double click sets, and the picker stays open with the focus on it.
    let item = p.pick.shown()[1];
    let (x, y) = card_of(&p, item).unwrap();
    post(WM_LBUTTONDOWN, 1, at(x, y));
    post(WM_LBUTTONUP, 0, at(x, y));
    post(WM_LBUTTONDBLCLK, 1, at(x, y));
    post(WM_LBUTTONUP, 0, at(x, y));
    let want = p.pick.items()[item].path.clone();
    run(&mut p, &mut seen, 60);
    let sets = seen.said.iter().filter(|s| matches!(s, WallSaid::Set { path, .. } if *path == want)).count();
    let stayed = p.is_open();
    let focused = p.pick.focused().is_some_and(|i| i.path == want);
    for _ in 0..40 {
        run(&mut p, &mut seen, 250);
        if seen.landed.contains(&want) {
            break;
        }
    }
    check(
        &format!("a double click sets it once ({sets}), the picker stays open ({stayed}) with the focus on it ({focused}), and it lands"),
        sets == 1 && stayed && focused && seen.landed.contains(&want) && nightsky_win::wallpaper::current_on(&monitors[0].id).is_some_and(|c| nightsky_win::wallpaper::same_screen(&c, &want)),
    );
    run(&mut p, &mut seen, 1000);
    // Opened afresh for the rest.
    p.close_now();
    run(&mut p, &mut seen, 300);
    p.show(WallShow::Open(Box::new(super::super::Opening { screen, current: nightsky_win::wallpaper::current_on(&monitors[0].id), style: WallPicker::Coverflow, transitions: vec![Effect::Skwd("fade")], moving: false, close_after: false, hold: None })));
    p.show(WallShow::Items(items.clone()));
    run(&mut p, &mut seen, 1200);

    // A card dragged onto the screens' map is set on that screen.
    let item = p.pick.shown()[3];
    let (x, y) = card_of(&p, item).unwrap();
    post(WM_LBUTTONDOWN, 1, at(x, y));
    run(&mut p, &mut seen, 100);
    post(WM_MOUSEMOVE, 1, at(x + 40.0, y - 40.0));
    run(&mut p, &mut seen, 150);
    let map = p.monitors.clone();
    let (mx, my) = (map[0].0 + map[0].2 * 0.5, map[0].1 + map[0].3 * 0.5);
    post(WM_MOUSEMOVE, 1, at(mx, my));
    run(&mut p, &mut seen, 150);
    let dragging = p.dragging.is_some();
    post(WM_LBUTTONUP, 0, at(mx, my));
    let want = p.pick.items()[item].path.clone();
    for _ in 0..40 {
        run(&mut p, &mut seen, 250);
        if seen.landed.contains(&want) {
            break;
        }
    }
    check("a card dragged onto the first screen in the map is set there", dragging && seen.landed.contains(&want));
    run(&mut p, &mut seen, 1000);

    // The dial, as its routes reach the picker.
    let was = p.pick.focus();
    p.nav(Nav::Turn(was == 0));
    run(&mut p, &mut seen, 200);
    let now_at = p.pick.focus();
    let turned = now_at == if was == 0 { 1 } else { was - 1 };
    let before_turn = p.pick.transition();
    p.nav(Nav::Panel(true));
    run(&mut p, &mut seen, 200);
    check(&format!("the dial turns ({was} to {now_at}), and press-and-turn changes the transition ({before_turn:?} to {:?})", p.pick.transition()), turned && p.pick.transition().is_some() && p.pick.transition() != before_turn);
    let covers = seen.cover_frames;
    p.nav(Nav::Menu);
    run(&mut p, &mut seen, 1800);
    let held = seen.cover_frames - covers;
    p.nav(Nav::MenuUp);
    run(&mut p, &mut seen, 600);
    let after = seen.cover_frames;
    run(&mut p, &mut seen, 300);
    check(&format!("the lower right key held previews full screen ({held}) until let go"), held > 10 && seen.cover_frames == after && p.pick.menu().is_none());
    p.nav(Nav::Menu);
    run(&mut p, &mut seen, 100);
    p.nav(Nav::MenuUp);
    run(&mut p, &mut seen, 200);
    let menu = p.pick.menu().is_some();
    p.nav(Nav::Back);
    check("tapped, it opens the menu", menu);
    // The picker closed; open it again for the buttons.
    run(&mut p, &mut seen, 800);
    p.show(WallShow::Open(Box::new(super::super::Opening { screen, current: nightsky_win::wallpaper::current_on(&monitors[0].id), style: WallPicker::Coverflow, transitions: vec![Effect::Skwd("fade")], moving: false, close_after: false, hold: None })));
    p.show(WallShow::Items(items.clone()));
    run(&mut p, &mut seen, 1200);
    let was = p.pick.focus();
    p.nav(Nav::Button(Button::Shuffle));
    run(&mut p, &mut seen, 200);
    let shuffled = p.pick.focus() != was;
    p.nav(Nav::Button(Button::Sort));
    p.nav(Nav::Button(Button::Source));
    run(&mut p, &mut seen, 200);
    check("the dial's keys press the buttons (shuffle, sort, source)", shuffled && p.pick.sort() == super::super::pick::Sort::Date && p.pick.source() == Source::Favourites);
    key(0x1B);
    run(&mut p, &mut seen, 300);
    key(0x1B);
    run(&mut p, &mut seen, 1500);
    check("Escape closes it", !p.is_open() && seen.said.iter().filter(|s| matches!(s, WallSaid::Closed)).count() >= 2);

    // Everyday use: a video card that moves when focused, a set as a
    // source, hidden ones, and Never again from the menu.
    run(&mut p, &mut seen, 800);
    let clip = dir.join("Zebra clip.mp4");
    nightsky_win::video::write_test_clip(&clip, 640, 400, 30, 30).unwrap();
    let clip = clip.display().to_string();
    let mut with_video = items.clone();
    with_video.push(Item { path: clip.clone(), name: "Zebra clip".into(), folder: "Live test".into(), colour: None, modified: 2000, source: Source::Folders, thumb: None, plays: None });
    p.show(WallShow::Open(Box::new(super::super::Opening { screen, current: nightsky_win::wallpaper::current_on(&monitors[0].id), style: WallPicker::Strip, transitions: vec![Effect::Skwd("fade")], moving: true, close_after: false, hold: None })));
    p.show(WallShow::Items(with_video));
    let norm = crate::everyday::library::norm;
    p.show(WallShow::Sets { sets: vec![super::super::pick::PickSet { name: "Calm".into(), members: [norm(&pictures[0].1)].into() }], hidden: vec![pictures[1].1.clone()], ticked: Vec::new() });
    run(&mut p, &mut seen, 1200);
    check("a hidden picture isn't a card", shown(&p) == ["Amber", "Green hill", "Red rock", "Zebra clip"]);
    key(0x23);
    let mut plays = 0;
    for _ in 0..12 {
        run(&mut p, &mut seen, 150);
        plays += usize::from(p.stage.plays(stage::key_of(&clip)));
    }
    check(&format!("the focused video moves on its card ({plays} looks)"), p.pick.focused().is_some_and(|i| i.path == clip) && plays >= 5);
    key(0x24);
    run(&mut p, &mut seen, 300);
    key(0x48);
    ch('h');
    run(&mut p, &mut seen, 300);
    check("H shows the hidden one", shown(&p).iter().any(|n| n == "Blue lake") && p.pick.query().is_empty());
    key(0x48);
    ch('h');
    run(&mut p, &mut seen, 300);
    key(0x09);
    run(&mut p, &mut seen, 150);
    key(0x09);
    run(&mut p, &mut seen, 300);
    check("Tab goes round to the set, by its name", p.pick.source_name() == "Calm" && shown(&p) == ["Amber"]);
    key(0x09);
    run(&mut p, &mut seen, 300);
    // The menu of the first card: Never show again.
    key(0x24);
    run(&mut p, &mut seen, 200);
    key(0x5D);
    run(&mut p, &mut seen, 300);
    let entries = p.pick.menu().map(|m| m.entries.clone()).unwrap_or_default();
    let at = entries.iter().position(|e| *e == super::super::pick::Entry::Hide(true));
    if let Some(at) = at {
        for _ in 0..at {
            key(0x28);
            run(&mut p, &mut seen, 80);
        }
        key(0x0D);
        run(&mut p, &mut seen, 400);
    }
    let added = entries.contains(&super::super::pick::Entry::AddTo(0, false));
    check("the menu offers the set (Amber is in it) and Never show again; chosen, the card goes", added && at.is_some() && seen.said.iter().any(|s| matches!(s, WallSaid::Hide { on: true, .. })) && !shown(&p).iter().any(|n| n == "Amber"));
    key(0x1B);
    run(&mut p, &mut seen, 1500);
    check("Escape closes it again", !p.is_open());

    // Each style takes the same controls: the dial, the keys and a
    // click on a card (through its own hit shape), then Escape.
    let at = |x: f32, y: f32| (((y * scale) as i32 as isize) << 16) | ((x * scale) as i32 as isize & 0xFFFF);
    for &style in WallPicker::ALL {
        run(&mut p, &mut seen, 600);
        let name = style.label();
        p.show(WallShow::Open(Box::new(super::super::Opening { screen, current: nightsky_win::wallpaper::current_on(&monitors[0].id), style, transitions: vec![Effect::Skwd("fade"), Effect::Skwd("iris")], moving: false, close_after: false, hold: None })));
        p.show(WallShow::Items(items.clone()));
        run(&mut p, &mut seen, 900);
        let open = p.is_open() && p.stage.frame().hits.len() >= 3;
        key(0x24);
        run(&mut p, &mut seen, 200);
        p.nav(Nav::Turn(true));
        run(&mut p, &mut seen, 500);
        let dial = p.pick.focus() == 1;
        key(0x27);
        run(&mut p, &mut seen, 500);
        let keys = p.pick.focus() == 2;
        // A neighbour where it shows: a fan's cards overlap, and a
        // spiral or a tunnel lets the passed ones go, so the next one.
        let spot = [p.pick.shown()[3], p.pick.shown()[1]].into_iter().find_map(|item| spot(&p, item).map(|s| (item, s)));
        let clicked = match spot {
            Some((item, (x, y))) => {
                post(WM_LBUTTONDOWN, 1, at(x, y));
                post(WM_LBUTTONUP, 0, at(x, y));
                run(&mut p, &mut seen, 500);
                p.pick.focused().is_some_and(|i| i.path == p.pick.items()[item].path)
            }
            None => false,
        };
        let was = p.pick.transition();
        key(0x54);
        ch('t');
        run(&mut p, &mut seen, 200);
        let t = p.pick.transition() != was && p.pick.query().is_empty();
        key(0x1B);
        run(&mut p, &mut seen, 1500);
        check(&format!("{name}: opens ({open}), the dial ({dial}), the arrows ({keys}), a click ({clicked}), T ({t}), Escape closes"), open && dial && keys && clicked && t && !p.is_open());
    }

    p.close_now();
    drop(p);
    drop(put_back);
    if report.iter().any(|(_, ok)| !ok) {
        for line in seen.log.iter().filter(|l| !l.contains("Thumb")) {
            println!("{line}");
        }
    }
    let failed: Vec<&String> = report.iter().filter(|(_, ok)| !ok).map(|(w, _)| w).collect();
    assert!(failed.is_empty(), "{failed:?}");
}

#[test]
fn transitions_read_as_words() {
    assert_eq!(title_of("clock-sweep"), "Clock sweep");
    assert_eq!(title_of("crt"), "Crt");
    assert_eq!(title_of(""), "");
}

#[test]
fn a_crop_keeps_the_card_shape_from_the_middle() {
    let r = crop(400.0, 400.0, 1.6);
    assert_eq!((r.left, r.top, r.right, r.bottom), (0.0, 75.0, 400.0, 325.0));
    let r = crop(800.0, 250.0, 1.6);
    assert_eq!((r.left, r.right), (200.0, 600.0));
}

/// The window in front: its handle, class and process.
fn front_window() -> (isize, String, u32) {
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId};
    // SAFETY: plain queries into locals.
    unsafe {
        let w = GetForegroundWindow();
        let mut class = [0u16; 64];
        let n = GetClassNameW(w, &mut class).max(0) as usize;
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        (w.0 as isize, String::from_utf16_lossy(&class[..n]), pid)
    }
}

/// This thread's active window: the picker's thread must not go on
/// holding the hidden picker as it once did after U's dialog closed
/// (measured: the next opening then never got the keyboard).
fn active_here() -> isize {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GetGUIThreadInfo};
    let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: a plain query into a sized struct.
    let _ = unsafe { GetGUIThreadInfo(GetCurrentThreadId(), &mut info) };
    info.hwndActive.0 as isize
}

/// The window with the keyboard inside `dialog`'s thread, and its class.
fn focus_in(dialog: HWND) -> (isize, String) {
    use windows::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId};
    let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: plain queries into a sized struct.
    unsafe {
        let thread = GetWindowThreadProcessId(dialog, None);
        let _ = GetGUIThreadInfo(thread, &mut info);
    }
    (info.hwndFocus.0 as isize, nightsky_win::focus::class(info.hwndFocus.0 as isize))
}

/// Escape typed as the keyboard does (down, then up 40 ms later): only
/// once the window it's meant for is checked to be in front.
fn type_escape() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_ESCAPE};
    let key = |up: bool| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_ESCAPE, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, ..Default::default() } } };
    // SAFETY: one key, down then up.
    unsafe {
        SendInput(&[key(false)], std::mem::size_of::<INPUT>() as i32);
        std::thread::sleep(Duration::from_millis(40));
        SendInput(&[key(true)], std::mem::size_of::<INPUT>() as i32);
    }
}

/// A plain window in another process (this test program started again
/// as [`picker_stage_in_another_process`]): Windows always lets a
/// program give the keyboard to its own windows, so only another
/// process's shows whether the picker gives it back to an app.
struct OtherStage {
    child: std::process::Child,
    hwnd: isize,
}

impl OtherStage {
    /// `pump_ms`: how often its thread takes its messages; `shown`: whether
    /// its window is ever shown (one in front but never shown is what a
    /// program started hidden has).
    fn new(pump_ms: u64, shown: bool) -> Self {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["island::wallpick::view::tests::picker_stage_in_another_process", "--ignored", "--exact", "--nocapture", "--test-threads=1"])
            .env("NIGHTSKY_PICKER_STAGE", pump_ms.to_string())
            .env("NIGHTSKY_PICKER_STAGE_SHOWN", if shown { "1" } else { "0" })
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the stage's process");
        let out = BufReader::new(child.stdout.take().unwrap());
        let hwnd = out.lines().map_while(Result::ok).find_map(|l| l.split_once("STAGE ").and_then(|(_, h)| h.split_whitespace().next()?.parse::<isize>().ok())).expect("the stage's window");
        Self { child, hwnd }
    }
}

impl Drop for OtherStage {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The other process's side of [`OtherStage`].
#[test]
#[ignore = "only the stage of the picker's keyboard check, started by it"]
fn picker_stage_in_another_process() {
    use std::io::{Read, Write};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DefWindowProcW, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SW_SHOW, ShowWindow, WINDOW_EX_STYLE, WNDCLASSW, WS_OVERLAPPEDWINDOW};
    use windows::core::w;
    extern "system" fn plain(hwnd: HWND, msg: u32, wp: windows::Win32::Foundation::WPARAM, lp: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
        // SAFETY: the default handling of the stage's own messages.
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }
    let Some(pump_ms) = std::env::var("NIGHTSKY_PICKER_STAGE").ok().and_then(|v| v.parse::<u64>().ok()) else { return };
    // SAFETY: the stage's own window, made, shown and pumped on this thread.
    let hwnd = unsafe {
        let instance = GetModuleHandleW(None).unwrap();
        let class = w!("NightSky-picker-stage");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("Project Night Sky picker check"), WS_OVERLAPPEDWINDOW, 120, 120, 420, 240, None, None, Some(instance.into()), None).unwrap();
        // The first show takes the starting process's show state: the second shows it.
        if std::env::var("NIGHTSKY_PICKER_STAGE_SHOWN").as_deref() != Ok("0") {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        hwnd
    };
    println!("\nSTAGE {}", hwnd.0 as isize);
    let _ = std::io::stdout().flush();
    let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let c = closed.clone();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        c.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let until = Instant::now() + Duration::from_secs(60);
    while !closed.load(std::sync::atomic::Ordering::Relaxed) && Instant::now() < until {
        let mut msg = MSG::default();
        // SAFETY: this thread's own messages.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(pump_ms));
    }
}

/// The picker gives the keyboard back to the app that had it, by every
/// way out, with that app in another process: Esc (a quick app, and ones
/// that take their messages every 400 and 900 ms), Esc after U's Open
/// dialog was opened over it and cancelled, and the toggle. Each time the
/// stage must end in front (or Windows' Ghost standing in for it), the
/// picker hidden, and the picker's thread never held up over 200 ms. Hold the screen lock and set
/// `NIGHTSKY_PICKER_LIVE=1`; nothing of yours is touched (no wallpaper
/// change, no keys typed anywhere but posted to the test's windows).
#[test]
#[ignore = "live: opens the picker over a stage window of its own"]
fn live_picker_gives_the_keyboard_back() {
    use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, FindWindowExW, GW_OWNER, GetWindow, IsWindowVisible, MSG, PM_REMOVE, PeekMessageW, PostMessageW, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WM_KEYUP};
    use windows::core::w;

    use super::super::super::Show;

    if std::env::var_os("NIGHTSKY_PICKER_LIVE").is_none() {
        return;
    }
    let log = std::env::temp_dir().join(format!("nightsky-picker-live-{}.log", std::process::id()));
    crate::log::init(&log);
    // SAFETY: before any window of this test.
    unsafe {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext};
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let _queue = super::super::super::gfx::dispatcher_queue();
    // SAFETY: COM for the thumbnails on this test thread.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let theme = nightsky_theme::by_id("graphite");
    let (tx, shows) = std::sync::mpsc::channel::<Show>();
    let island = Island { tx, hwnd: Arc::default(), enabled: Arc::new(std::sync::atomic::AtomicBool::new(true)), media: Arc::default(), dock: Arc::default(), start: Arc::default(), wall: Arc::default(), menu: Arc::default(), board: Arc::default(), lasting: Arc::default(), overview: Arc::default() };
    let mut p = WallPick::new(island, Arc::new(theme));
    // SAFETY: a plain query.
    let screen = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
    let opening = || WallShow::Open(Box::new(super::super::Opening { screen, current: None, style: nightsky_theme::WallPicker::Strip, transitions: vec![Effect::Skwd("fade")], moving: false, close_after: false, hold: None }));
    // Runs the picker as the island thread does (nothing it says is acted on).
    let mut last = Instant::now();
    // The longest each part of a loop took (messages, turn, step), in ms:
    // anything long is this thread waiting on another program.
    let slowest = std::cell::Cell::new([0u128; 3]);
    let mut spin = |p: &mut WallPick, ms: u64| {
        let until = Instant::now() + Duration::from_millis(ms);
        let note = |k: usize, since: Instant| {
            let mut s = slowest.get();
            s[k] = s[k].max(since.elapsed().as_millis());
            slowest.set(s);
        };
        while Instant::now() < until {
            let mut msg = MSG::default();
            let t = Instant::now();
            // SAFETY: this thread's own messages.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
            note(0, t);
            let t = Instant::now();
            p.turn(Instant::now());
            note(1, t);
            while let Ok(show) = shows.try_recv() {
                if let Show::WallPick(ws) = show {
                    p.show(ws);
                }
            }
            let _ = p.said();
            let now = Instant::now();
            p.step((now - last).as_secs_f32().min(0.05));
            note(2, now);
            last = now;
            std::thread::sleep(Duration::from_millis(4));
        }
    };
    let names = |stage: isize, picker: isize| {
        move |(w, class, pid): (isize, String, u32)| {
            if w == stage {
                "the stage".to_string()
            } else if w == picker {
                // SAFETY: a plain query.
                format!("the picker ({})", if unsafe { IsWindowVisible(HWND(picker as *mut _)) }.as_bool() { "shown" } else { "HIDDEN" })
            } else {
                format!("{class} (pid {pid})")
            }
        }
    };
    // Each case: its name, how often the stage takes its messages, and the way out.
    #[derive(Clone, Copy, PartialEq)]
    enum Out {
        Esc,
        Toggle,
        /// U's Open dialog, cancelled, then Esc.
        DialogThenEsc,
        /// U's Open dialog left up, then the toggle or the dial's Back.
        DialogThenToggle,
        DialogThenBack,
        /// U's Open dialog up, you go to the app (as a click on it would), then the toggle.
        DialogAwayThenToggle,
        /// U's Open dialog, Escape typed into it this many ms after it was in front.
        DialogEscape(u64),
    }
    let cases: Vec<(String, u64, Out)> = vec![
        ("Esc".into(), 15, Out::Esc),
        ("Esc, slow app".into(), 400, Out::Esc),
        ("Esc, slower app".into(), 900, Out::Esc),
        ("U's dialog cancelled, then Esc".into(), 15, Out::DialogThenEsc),
        ("U's dialog up, then the toggle".into(), 15, Out::DialogThenToggle),
        ("U's dialog up, then the dial's Back".into(), 15, Out::DialogThenBack),
        ("U's dialog up, then the toggle, slow app".into(), 400, Out::DialogThenToggle),
        ("U's dialog up, you go to the app, then the toggle".into(), 15, Out::DialogAwayThenToggle),
        ("the toggle".into(), 15, Out::Toggle),
        ("Esc, an app never shown".into(), 15, Out::Esc),
        ("U's dialog up, then the toggle, an app never shown".into(), 15, Out::DialogThenToggle),
    ]
    .into_iter()
    .chain([150u64, 300, 500, 800, 1500].map(|ms| (format!("Escape typed into U's dialog after {ms} ms"), 15, Out::DialogEscape(ms))))
    .filter(|(name, _, _)| std::env::var("NIGHTSKY_PICKER_CASES").is_err() || std::env::var("NIGHTSKY_PICKER_CASES").is_ok_and(|c| c.split(';').any(|w| name.contains(w))))
    .collect();
    let mut failed = Vec::new();
    for (case, pump_ms, out) in cases {
        let case = case.as_str();
        let stage = OtherStage::new(pump_ms, !case.contains("never shown"));
        let mut tries = 0;
        while front_window().0 != stage.hwnd && tries < 20 {
            nightsky_win::focus::take_forward(stage.hwnd);
            std::thread::sleep(Duration::from_millis(100));
            tries += 1;
        }
        if front_window().0 != stage.hwnd {
            println!("{case}: the stage never came to the front ({:?}); skipped", front_window());
            failed.push(case.to_string());
            continue;
        }
        p.show(opening());
        // The keyboard is in the key window; the cards never take it.
        let picker = p.key_hwnd().map_or(0, |h| h.0 as isize);
        let cards = p.hwnd().map_or(0, |h| h.0 as isize);
        // As you would: the picker has the keyboard before you leave it
        // (opening over a busy app, that takes until the app answers).
        let opened = Instant::now();
        while front_window().0 != picker && opened.elapsed() < Duration::from_secs(4) {
            spin(&mut p, 20);
        }
        println!("{case}: the picker had the keyboard after {} ms", opened.elapsed().as_millis());
        spin(&mut p, 500);
        let name = names(stage.hwnd, picker);
        println!("{case}: stage pumping every {pump_ms} ms; with the picker open, in front: {}", name(front_window()));
        // Wallpaper Engine plays only while a small unowned window is in front.
        if front_window().0 == cards {
            println!("{case}: the CARDS window took the keyboard");
            failed.push(case.to_string());
        }
        let mut dialog_left = None;
        if out != Out::Esc && out != Out::Toggle {
            // As U does: Windows' Open dialog over the picker, on a thread of its own.
            let owner = picker;
            let dialog = std::thread::spawn(move || {
                // SAFETY: COM for the dialog on this thread.
                let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
                nightsky_win::apps::pick_png("Picker check", Some(owner))
            });
            let mut found = None;
            let until = Instant::now() + Duration::from_secs(4);
            while found.is_none() && Instant::now() < until {
                spin(&mut p, 5);
                // SAFETY: plain lookups of dialogs, kept to the one the picker owns.
                let mut after = None;
                loop {
                    let Ok(d) = (unsafe { FindWindowExW(None, after, w!("#32770"), None) }) else { break };
                    if unsafe { GetWindow(d, GW_OWNER) }.is_ok_and(|o| o.0 as isize == owner) {
                        found = Some(d);
                        break;
                    }
                    after = Some(d);
                }
            }
            let Some(d) = found else {
                println!("{case}: no dialog came");
                failed.push(case.to_string());
                continue;
            };
            // From the moment it's in front.
            let shown_at = Instant::now();
            while front_window().0 != d.0 as isize && shown_at.elapsed() < Duration::from_secs(3) {
                spin(&mut p, 5);
            }
            let in_front = Instant::now();
            println!("{case}: dialog found, in front {} ms later", (in_front - shown_at).as_millis());
            if let Out::DialogEscape(ms) = out {
                while in_front.elapsed() < Duration::from_millis(ms) {
                    spin(&mut p, 5);
                }
                let (focus, focus_class) = focus_in(d);
                // Typed only into the test's own dialog, checked just before.
                if front_window().0 == d.0 as isize {
                    type_escape();
                } else {
                    println!("{case}: REFUSED Escape: in front {:?}", front_window());
                }
                let typed = Instant::now();
                let mut gone_after = None;
                while typed.elapsed() < Duration::from_millis(1200) {
                    spin(&mut p, 5);
                    if gone_after.is_none() && dialog.is_finished() {
                        gone_after = Some(typed.elapsed().as_millis());
                    }
                }
                println!("{case}: keyboard focus in the dialog at the press {focus:#x} {focus_class}; the dialog closed: {gone_after:?} ms; then in front: {}; the picker open: {}", name(front_window()), p.is_open());
            } else {
                spin(&mut p, 600);
            }
            println!("{case}: with the dialog up, in front: {}; the picker open: {}", name(front_window()), p.is_open());
            if matches!(out, Out::DialogThenToggle | Out::DialogThenBack | Out::DialogAwayThenToggle) {
                if out == Out::DialogAwayThenToggle {
                    nightsky_win::focus::take_forward(stage.hwnd);
                    spin(&mut p, 400);
                    println!("{case}: gone to the app, in front: {}; the picker open: {}", name(front_window()), p.is_open());
                }
                dialog_left = Some((d, dialog));
            } else {
                // Cancel, as its button does (asked again until it goes).
                let until = Instant::now() + Duration::from_secs(6);
                while !dialog.is_finished() && Instant::now() < until {
                    // SAFETY: the test's own dialog.
                    let _ = unsafe { PostMessageW(Some(d), WM_COMMAND, WPARAM(2), LPARAM(0)) };
                    spin(&mut p, 400);
                }
                if !dialog.is_finished() {
                    // SAFETY: as above, the last resort.
                    let _ = unsafe { PostMessageW(Some(d), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                    spin(&mut p, 1000);
                }
                let back = if dialog.is_finished() { dialog.join().ok().flatten() } else { Some("STILL OPEN".into()) };
                spin(&mut p, 600);
                println!("{case}: dialog cancelled ({back:?}); in front: {}; the picker open: {}", name(front_window()), p.is_open());
            }
        }
        match out {
            Out::Toggle | Out::DialogThenToggle | Out::DialogAwayThenToggle => p.show(opening()),
            Out::DialogThenBack => p.nav(Nav::Back),
            // SAFETY: Esc posted to the test's own picker window.
            _ => unsafe {
                let _ = PostMessageW(Some(HWND(picker as *mut _)), WM_KEYDOWN, WPARAM(0x1B), LPARAM(0));
                let _ = PostMessageW(Some(HWND(picker as *mut _)), WM_KEYUP, WPARAM(0x1B), LPARAM(0));
            },
        }
        slowest.set([0; 3]);
        // Watched for three seconds: it must end with the stage.
        let started = Instant::now();
        let mut seen: Vec<(u128, String)> = Vec::new();
        while started.elapsed() < Duration::from_secs(3) {
            spin(&mut p, 5);
            let now = format!("{}{}", name(front_window()), if p.parked { " [parked]" } else { "" });
            if seen.last().is_none_or(|l| l.1 != now) {
                seen.push((started.elapsed().as_millis(), now));
            }
        }
        // SAFETY: a plain query.
        let hidden = !unsafe { IsWindowVisible(HWND(picker as *mut _)) }.as_bool();
        // SAFETY: a plain query.
        let cards_hidden = !unsafe { IsWindowVisible(HWND(cards as *mut _)) }.as_bool();
        // Windows may stand a "Ghost" in for a stage slow to answer: it is the stage.
        let (fw, fclass, _) = front_window();
        let with_stage = fw == stage.hwnd || fclass == "Ghost";
        // The picker's thread never waits on the app.
        let quick = slowest.get().iter().all(|ms| *ms < 200);
        let mut ok = with_stage && hidden && cards_hidden && quick && !p.is_open();
        // Nor does this thread go on holding the hidden picker.
        let let_go = active_here() != picker;
        ok &= let_go;
        if let Some((d, dialog)) = dialog_left {
            let gone = dialog.is_finished();
            println!("{case}: the dialog gone with the picker: {gone}");
            ok &= gone;
            if !gone {
                // SAFETY: the test's own dialog, so the next case starts clean.
                let _ = unsafe { PostMessageW(Some(d), WM_COMMAND, WPARAM(2), LPARAM(0)) };
                spin(&mut p, 800);
            }
        }
        println!("{case}: in front after (ms, who): {seen:?}; the picker hidden: {hidden}; its thread let go of it: {let_go}; slowest messages / turn / step {:?} ms: {}", slowest.get(), if ok { "OK" } else { "FAILED" });
        if !ok {
            failed.push(case.to_string());
        }
        drop(stage);
    }
    println!("the picker's log:\n{}", std::fs::read_to_string(&log).unwrap_or_default());
    let _ = std::fs::remove_file(&log);
    assert!(failed.is_empty(), "the keyboard didn't come back: {failed:?}");
}

/// The live review's stage: a WinForms form in a pwsh started by
/// `Start-Process pwsh -WindowStyle Normal`, its console in Windows
/// Terminal. What's in front from its start, then the picker opened over
/// what's in front and closed by Esc: 1.5 s after the start as the review
/// did (reported only: the form shows itself and takes the keyboard when
/// it's ready), then with the form put in front first (checked: it has
/// the keyboard straight back). The picker's log lines are printed. Hold the screen
/// lock and set `NIGHTSKY_PICKER_LIVE=1`.
#[test]
#[ignore = "live: opens the picker over a pwsh form of its own"]
fn live_picker_over_the_review_stage() {
    use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, EnumWindows, GetWindowThreadProcessId, IsWindowVisible, MSG, PM_REMOVE, PeekMessageW, PostMessageW, WM_KEYDOWN, WM_KEYUP};

    use super::super::super::Show;

    if std::env::var_os("NIGHTSKY_PICKER_LIVE").is_none() {
        return;
    }
    let log = std::env::temp_dir().join(format!("nightsky-picker-review-{}.log", std::process::id()));
    crate::log::init(&log);
    // SAFETY: before any window of this test.
    unsafe {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext};
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let _queue = super::super::super::gfx::dispatcher_queue();
    // SAFETY: COM for the thumbnails on this test thread.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let (tx, shows) = std::sync::mpsc::channel::<Show>();
    let island = Island { tx, hwnd: Arc::default(), enabled: Arc::new(std::sync::atomic::AtomicBool::new(true)), media: Arc::default(), dock: Arc::default(), start: Arc::default(), wall: Arc::default(), menu: Arc::default(), board: Arc::default(), lasting: Arc::default(), overview: Arc::default() };
    let mut p = WallPick::new(island, Arc::new(nightsky_theme::by_id("graphite")));
    // SAFETY: a plain query.
    let screen = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
    let opening = || WallShow::Open(Box::new(super::super::Opening { screen, current: None, style: nightsky_theme::WallPicker::Strip, transitions: vec![Effect::Skwd("fade")], moving: false, close_after: false, hold: None }));
    let mut last = Instant::now();
    let mut spin = |p: &mut WallPick, ms: u64| {
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            let mut msg = MSG::default();
            // SAFETY: this thread's own messages.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
            p.turn(Instant::now());
            while let Ok(show) = shows.try_recv() {
                if let Show::WallPick(ws) = show {
                    p.show(ws);
                }
            }
            let _ = p.said();
            let now = Instant::now();
            p.step((now - last).as_secs_f32().min(0.05));
            last = now;
            std::thread::sleep(Duration::from_millis(4));
        }
    };
    // The review's stage script, word for word.
    let script = std::env::temp_dir().join(format!("nightsky-picker-stage-{}.ps1", std::process::id()));
    std::fs::write(
        &script,
        "Add-Type -AssemblyName System.Windows.Forms\n\
         $f = New-Object System.Windows.Forms.Form\n\
         $f.Text = 'nightsky review stage'; $f.Width = 420; $f.Height = 200; $f.StartPosition = 'CenterScreen'; $f.TopMost = $false\n\
         $t = New-Object System.Windows.Forms.Timer; $t.Interval = 1500\n\
         $t.Add_Tick({ $t.Stop() })\n\
         $f.Add_Shown({ $f.Activate(); $t.Start() })\n\
         $c = New-Object System.Windows.Forms.Timer; $c.Interval = 60000; $c.Add_Tick({ $f.Close() }); $c.Start()\n\
         [void]$f.ShowDialog()\n",
    )
    .unwrap();
    let mut failed = Vec::new();
    for force in [false, true] {
        let case = if force { "the form put in front first" } else { "as the review ran it" };
        // Started as the review starts it: Start-Process from a pwsh.
        let started = Instant::now();
        let out = std::process::Command::new("pwsh")
            .args(["-NoProfile", "-Command", &format!("(Start-Process pwsh -WindowStyle Normal -PassThru -ArgumentList '-NoProfile','-STA','-File','{}').Id", script.display())])
            .output()
            .expect("pwsh");
        let pid: u32 = String::from_utf8_lossy(&out.stdout).trim().parse().expect("the stage's process id");
        let stage_pid = pid;
        // Its form, once shown.
        let form = || -> isize {
            struct Find {
                pid: u32,
                found: isize,
            }
            unsafe extern "system" fn each(w: HWND, l: LPARAM) -> windows::core::BOOL {
                // SAFETY: `l` is the `Find` below, alive for the call.
                let f = unsafe { &mut *(l.0 as *mut Find) };
                let mut pid = 0;
                // SAFETY: plain queries.
                unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) };
                if pid == f.pid && nightsky_win::focus::class(w.0 as isize).starts_with("WindowsForms10.Window") && unsafe { IsWindowVisible(w) }.as_bool() {
                    f.found = w.0 as isize;
                }
                true.into()
            }
            let mut f = Find { pid: stage_pid, found: 0 };
            // SAFETY: the callback only reads windows and writes `f`.
            let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut f as *mut Find as isize)) };
            f.found
        };
        let mut form_hwnd = 0;
        let mut seen: Vec<(u128, String)> = Vec::new();
        let who = |form_hwnd: isize| {
            let (w, class, wpid) = front_window();
            if w == form_hwnd && w != 0 {
                "the form".to_string()
            } else if wpid == stage_pid {
                format!("{class} (the stage's pwsh)")
            } else {
                format!("{class} (pid {wpid})")
            }
        };
        // As the review: the picker 1.5 s after the start; the form first.
        let wait = Duration::from_millis(if force { 3000 } else { 1500 });
        while started.elapsed() < wait {
            std::thread::sleep(Duration::from_millis(5));
            if form_hwnd == 0 {
                form_hwnd = form();
            }
            let now = who(form_hwnd);
            if seen.last().is_none_or(|l| l.1 != now) {
                seen.push((started.elapsed().as_millis(), now));
            }
        }
        println!("{case}: from the start, in front (ms, who): {seen:?}; the form {form_hwnd:#x}");
        if force && form_hwnd == 0 {
            println!("{case}: no form came");
            failed.push(case);
            let _ = std::process::Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).output();
            continue;
        }
        if force {
            let mut tries = 0;
            while front_window().0 != form_hwnd && tries < 20 {
                nightsky_win::focus::take_forward(form_hwnd);
                std::thread::sleep(Duration::from_millis(100));
                tries += 1;
            }
        }
        let before = who(form_hwnd);
        p.show(opening());
        // The keyboard is in the key window; the cards never take it.
        let picker = p.key_hwnd().map_or(0, |h| h.0 as isize);
        let cards = p.hwnd().map_or(0, |h| h.0 as isize);
        assert_ne!(cards, picker, "the cards and the key window are two windows");
        let opened = Instant::now();
        while front_window().0 != picker && opened.elapsed() < Duration::from_secs(4) {
            spin(&mut p, 20);
        }
        spin(&mut p, 700);
        println!("{case}: in front as the picker opened: {before}");
        // SAFETY: Esc posted to the test's own picker window.
        unsafe {
            let _ = PostMessageW(Some(HWND(picker as *mut _)), WM_KEYDOWN, WPARAM(0x1B), LPARAM(0));
            let _ = PostMessageW(Some(HWND(picker as *mut _)), WM_KEYUP, WPARAM(0x1B), LPARAM(0));
        }
        let esc = Instant::now();
        let mut seen: Vec<(u128, String)> = Vec::new();
        while esc.elapsed() < Duration::from_secs(2) {
            spin(&mut p, 2);
            if form_hwnd == 0 {
                form_hwnd = form();
            }
            let now = if front_window().0 == picker { "the picker".to_string() } else { who(form_hwnd) };
            if seen.last().is_none_or(|l| l.1 != now) {
                seen.push((esc.elapsed().as_millis(), now));
            }
        }
        // What was in front as it opened has the keyboard first after Esc
        // (whatever takes it later on its own).
        let back = seen.iter().find(|l| !l.1.starts_with(" (pid 0)") && l.1 != "the picker").is_some_and(|l| l.1 == before);
        // As the review ran it, the form shows itself and takes the keyboard
        // when it's ready, whatever was in front: reported, not checked.
        println!("{case}: after Esc, in front (ms, who): {seen:?}: {}", if back { "OK, what was in front is again" } else if force { "FAILED" } else { "(not checked)" });
        if force && !back {
            failed.push(case);
        }
        let _ = std::process::Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).output();
        std::thread::sleep(Duration::from_millis(800));
    }
    let _ = std::fs::remove_file(&script);
    println!("the picker's log:\n{}", std::fs::read_to_string(&log).unwrap_or_default());
    let _ = std::fs::remove_file(&log);
    assert!(failed.is_empty(), "{failed:?}");
}
