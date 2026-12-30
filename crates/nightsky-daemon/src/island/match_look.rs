//! Pictures of the look in a wallpaper's colours, to look at.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nightsky_theme::AccentSource;
use nightsky_theme::look::{Look, Source};

use super::dock::{self, Dock, DockStatus};
use super::gfx::Offscreen;
use super::panel::{self, Panel, PanelKind, Seen};
use super::{DockShow, Show, scene};

/// Puts premultiplied `over` on the opaque `on` at (x, y).
fn put(on: &mut [u8], (w, h): (u32, u32), over: &[u8], (ow, oh): (u32, u32), x: i32, y: i32) {
    for oy in 0..oh as i32 {
        for ox in 0..ow as i32 {
            let (tx, ty) = (x + ox, y + oy);
            if tx < 0 || ty < 0 || tx >= w as i32 || ty >= h as i32 {
                continue;
            }
            let (i, o) = (((oy as u32 * ow + ox as u32) * 4) as usize, ((ty as u32 * w + tx as u32) * 4) as usize);
            let a = u32::from(over[i + 3]);
            for c in 0..3 {
                on[o + c] = (u32::from(over[i + c]) + u32::from(on[o + c]) * (255 - a) / 255).min(255) as u8;
            }
        }
    }
}

/// `NIGHTSKY_SHOTS` (where to), `NIGHTSKY_PICTURES` (a folder of wallpapers) and
/// `NIGHTSKY_THEME` (sortie): each picture with the dock, the island and a
/// panel over it, as light or dark and in the colours it asks for.
#[test]
#[ignore = "draws to pictures for a look (needs NIGHTSKY_SHOTS)"]
fn draws_the_look_in_each_wallpapers_colours() {
    let (Ok(dir), Ok(from)) = (std::env::var("NIGHTSKY_SHOTS"), std::env::var("NIGHTSKY_PICTURES")) else { return };
    let id = std::env::var("NIGHTSKY_THEME").unwrap_or_else(|_| "sortie".into());
    // SAFETY: COM for this test thread, for reading and writing pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let mut files: Vec<PathBuf> = std::fs::read_dir(from).unwrap().flatten().map(|e| e.path()).filter(|p| nightsky_win::wallpaper::is_picture(p)).collect();
    files.sort();
    let (w, h) = (1600u32, 1000u32);
    let none = std::collections::BTreeMap::new();
    for file in files {
        let Ok(p) = nightsky_win::picture::decode(&file.display().to_string(), |_, _| (w, h)) else { continue };
        let key = crate::vibe::colours::key_of(&file).expect("a key");
        let look = Look { theme: &id, layers: &none, source: Source::Follow(AccentSource::Wallpaper), all: true, turn: true, glass: None };
        let (theme, _) = nightsky_theme::look::draw(look, &[], key.mode(), |_| Some(key.colour.unwrap_or(0x808080)));
        let theme = Arc::new(theme);
        let (mut out, size) = (p.pixels, (p.width, p.height));
        let mut dock = Dock::new();
        dock.apply(DockShow::Items(super::tools::sample_apps()));
        dock.apply(DockShow::Status(Box::new(super::tools::sample_status())));
        for _ in 0..240 {
            dock.step(1.0 / 120.0);
        }
        let dh = (dock::HEAD + 72.0) as u32;
        let mut off = Offscreen::new(w, dh, 1.0).unwrap();
        off.set_theme(Arc::new(theme.for_dock()));
        let bar = off.render(|g| dock.draw(g, &mut |_, _| None)).unwrap();
        put(&mut out, size, &bar, (w, dh), 0, (h - dh) as i32);
        let status = DockStatus { volume: 0.42, battery: Some((76, false)), wifi_on: Some(true), outputs: vec![("a".into(), "Speakers".into(), true)], ..DockStatus::default() };
        let mut quick = Panel::new();
        quick.set_room(600.0);
        quick.open_it(PanelKind::Quick, panel::CANVAS.0 / 2.0);
        for _ in 0..600 {
            quick.step(1.0 / 120.0);
        }
        let (pw, ph) = (panel::CANVAS.0 as u32, panel::CANVAS.1 as u32);
        let mut off = Offscreen::new(pw, ph, 1.0).unwrap();
        off.set_theme(theme.clone());
        let seen = Seen { status: &status, tray: &[], item: None };
        let px = off.render(|g| quick.draw(g, &seen, panel::CANVAS.0, &|_| None)).unwrap();
        put(&mut out, size, &px, (pw, ph), (w - pw) as i32 - 20, (h - ph) as i32 - 80);
        let (iw, ih) = (scene::CANVAS_W as u32, scene::CANVAS_H as u32);
        let mut off = Offscreen::new(iw, ih, 1.0).unwrap();
        off.set_theme(theme.clone());
        let now = std::time::Instant::now();
        let mut island = scene::Scene::new();
        island.set_form(&theme);
        island.appear();
        island.apply(Show::Notice { icon: "notification".into(), title: "Build finished".into(), text: "Everything passed".into() }, now);
        for i in 0..120u64 {
            island.step(1.0 / 120.0, now + std::time::Duration::from_micros(i * 8333));
        }
        let px = off.render(|g| island.draw(g, now + std::time::Duration::from_secs(1))).unwrap();
        put(&mut out, size, &px, (iw, ih), (w as i32 - iw as i32) / 2, 0);
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        println!("{name}: {key:?} signal {:06X} panel {:06X} plate {:06X} ink {:06X}", theme.signal, theme.panel, theme.plate_lit, theme.ink);
        nightsky_win::image::save_png(&Path::new(&dir).join(format!("{id}-{name}.png")), &out, size.0, size.1).unwrap();
    }
}
