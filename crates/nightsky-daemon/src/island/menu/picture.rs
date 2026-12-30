//! Pictures of the crescent for Settings: what each of its styles looks like
//! in the theme that's on, drawn by the menu itself on nothing at all. They're
//! made on a thread of their own that ends with them.

use std::sync::Arc;

use nightsky_theme::{MenuForm, Theme};

use super::super::gfx::{Bitmaps, Offscreen};
use super::crescent::Crescent;
use super::model::{Line, Model};

/// How much of it there is to see, in DIPs from its centre: to the left, above
/// it, and in all.
const LEFT: f32 = 138.0;
const TOP: f32 = 206.0;
const WIDE: f32 = 376.0;
const HIGH: f32 = 400.0;
/// The option that's pointed at.
const CHOSEN: usize = 3;
/// The largest side anyone may ask for.
const MOST: u32 = 1600;

/// The options a file's menu has, with nothing behind any of them.
pub fn sample() -> Vec<Line> {
    let line = |id, text, icon: &'static str| Line::new(id, text).icon(icon);
    let list = |id: u32, names: &[&str]| names.iter().enumerate().map(|(i, n)| Line::new(id * 100 + i as u32, n)).collect::<Vec<_>>();
    vec![
        line(1, "Open", "open_file"),
        line(2, "Open with", "apps").behind(list(2, &["Photos", "Paint", "Notepad"])).count(3),
        line(3, "Cut", "cut"),
        line(4, "Copy", "copy"),
        line(5, "Rename", "rename"),
        line(6, "Apps", "component").behind(list(6, &["Add to archive", "Share"])).count(2),
        line(7, "More", "more").behind(list(7, &["Copy path", "Pin to Start", "Properties"])),
        line(8, "Delete", "bin").careful(),
    ]
}

/// The crescent in each of these styles as PNGs, in the order asked for, each
/// `size` pixels with the whole of it in the middle; none where one couldn't
/// be drawn.
pub fn pictures(theme: &Theme, forms: &[MenuForm], size: (u32, u32)) -> Vec<Option<Vec<u8>>> {
    forms.iter().map(|form| picture(theme, *form, size).and_then(|px| nightsky_win::image::png_of(&crate::desk::cutout::straight(&px), size.0, size.1))).collect()
}

fn picture(theme: &Theme, form: MenuForm, (w, h): (u32, u32)) -> Option<Vec<u8>> {
    if !(1..=MOST).contains(&w) || !(1..=MOST).contains(&h) {
        return None;
    }
    let scale = (w as f32 / WIDE).min(h as f32 / HIGH);
    let mut model = Model::new(sample());
    model.point(0, CHOSEN);
    let mut c = Crescent::new(form, model.lines(0).len(), (1000.0, 1000.0), (2000.0, 2000.0));
    // It says which option that is, and here takes the room of the menu itself.
    c.tabbed = false;
    let own = c.window();
    let (ow, oh) = ((own.w * scale).ceil() as u32, (own.h * scale).ceil() as u32);
    let mut off = Offscreen::new(ow, oh, scale).ok()?;
    let mut theme = theme.clone();
    theme.menu_form = form;
    off.set_theme(Arc::new(theme));
    let mut bitmaps = Bitmaps::new(8);
    c.follow(off.gfx(), &model);
    c.finish();
    c.ready(off.gfx(), &model, &mut bitmaps);
    let drawn = off.render(|g| c.paint(g, &model, "File", &mut bitmaps)).ok()?;
    // What there is to see of its window, in the middle of the picture.
    let from = |centre: f32, before: f32, all: f32, side: u32| ((centre - before) * scale - (side as f32 - all * scale) / 2.0).round() as i32;
    let (x, y) = (from(c.centre.0 - own.x, LEFT, WIDE, w), from(c.centre.1 - own.y, TOP, HIGH, h));
    let mut out = vec![0u8; (w * h * 4) as usize];
    for row in 0..h as i32 {
        let at = y + row;
        if !(0..oh as i32).contains(&at) {
            continue;
        }
        let (left, right) = (x.max(0), (x + w as i32).min(ow as i32));
        if left >= right {
            continue;
        }
        let there = ((at * ow as i32 + left) * 4) as usize;
        let here = ((row * w as i32 + left - x) * 4) as usize;
        let n = ((right - left) * 4) as usize;
        out[here..here + n].copy_from_slice(&drawn[there..there + n]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::island::strips;

    const FORMS: [MenuForm; 8] = [MenuForm::Blades, MenuForm::Ink, MenuForm::Wings, MenuForm::Trails, MenuForm::Field, MenuForm::Reactor, MenuForm::Scope, MenuForm::Console];

    /// The box of what is solid in it, in pixels: left, top, right, bottom. (The
    /// hexagons have faint lines that run on out of the picture.)
    fn drawn(px: &[u8], w: u32) -> (u32, u32, u32, u32) {
        let mut b = (u32::MAX, u32::MAX, 0, 0);
        for (i, _) in px.chunks_exact(4).enumerate().filter(|(_, p)| p[3] > 160) {
            let (x, y) = (i as u32 % w, i as u32 / w);
            b = (b.0.min(x), b.1.min(y), b.2.max(x + 1), b.3.max(y + 1));
        }
        b
    }

    /// Every style is all there, fills its picture and differs from the others.
    #[test]
    fn each_style_has_a_picture_with_all_of_it_in() {
        let dir = strips::dir();
        for theme in ["graphite", "washi", "neo-tokyo", "bridge"] {
            let theme = nightsky_theme::by_id(theme);
            let (w, h) = (376, 400);
            let all: Vec<Vec<u8>> = FORMS.iter().map(|f| picture(&theme, *f, (w, h)).expect("it's drawn")).collect();
            for (i, px) in all.iter().enumerate() {
                let b = drawn(px, w);
                assert!(b.0 > 0 && b.1 > 0 && b.2 < w && b.3 < h, "{} {:?}: {b:?}", theme.name, FORMS[i]);
                assert!(b.2 - b.0 > 260 && b.3 - b.1 > 320, "{} {:?}: {b:?}", theme.name, FORMS[i]);
                assert!(all[i + 1..].iter().all(|o| o != px), "{:?} looks like another", FORMS[i]);
                if let Some(dir) = &dir {
                    let _ = nightsky_win::image::save_png(&dir.join(format!("menu-style-{}-{i}.png", theme.name)), &crate::desk::cutout::straight(px), w, h);
                }
            }
        }
    }

    /// The pictures Settings shows in a browser, where there's no Night Sky to
    /// ask: `apps/settings/preview/menu-<theme>-<dark|light>.json`.
    #[test]
    #[ignore = "writes the browser preview's pictures"]
    fn preview_menu() {
        use base64::Engine as _;
        // SAFETY: COM for this test thread, for writing the pictures.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/settings/preview");
        std::fs::create_dir_all(&dir).unwrap();
        for id in ["graphite", "washi", "neo-tokyo", "bridge", "sortie", "mother", "halftone"] {
            for (name, mode) in [("dark", nightsky_theme::Mode::Dark), ("light", nightsky_theme::Mode::Light)] {
                let theme = nightsky_theme::resolve_for(id, &[], mode).0;
                let made = pictures(&theme, &FORMS, (564, 600));
                let all: serde_json::Map<String, serde_json::Value> = FORMS.iter().zip(made).map(|(f, png)| (f.id().to_string(), base64::engine::general_purpose::STANDARD.encode(png.unwrap()).into())).collect();
                std::fs::write(dir.join(format!("menu-{id}-{name}.json")), serde_json::Value::from(all).to_string()).unwrap();
            }
        }
    }

    #[test]
    fn a_picture_is_as_asked_whatever_its_shape_and_never_huge() {
        let theme = nightsky_theme::by_id("graphite");
        // SAFETY: COM for this test thread, for writing the pictures.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        for size in [(120, 300), (600, 200), (171, 205)] {
            assert_eq!(picture(&theme, MenuForm::Ink, size).map(|p| p.len()), Some((size.0 * size.1 * 4) as usize));
        }
        let made = pictures(&theme, &[MenuForm::Ink, MenuForm::Scope], (171, 205));
        assert!(made.len() == 2 && made.iter().all(|p| p.as_ref().is_some_and(|p| p.starts_with(b"\x89PNG"))));
        for size in [(0, 10), (10, 0), (MOST + 1, 10)] {
            assert!(pictures(&theme, &[MenuForm::Ink], size) == [None]);
        }
    }
}
