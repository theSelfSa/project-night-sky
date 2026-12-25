//! The clipboard panel and the shortcut sheet drawn off screen to pictures in
//! NIGHTSKY_SHOTS, and what a frame of them costs. Made-up copies only.

use std::sync::Arc;
use std::time::Instant;

use nightsky_engine::{Config, Engine, Focus};

use super::model::{Act, Model, tests::copy};
use super::view::{Moves, paint, parts};
use super::*;
use crate::island::gfx::{Bitmaps, Offscreen, in_our_fonts};

const AREA: (f32, f32) = (1536.0, 816.0);

fn com() {
    // SAFETY: COM for this test's thread, which saves pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
}

fn picture() -> Small {
    let (width, height) = (232u32, 100u32);
    let pixels = (0..width * height).flat_map(|i| [(i % width) as u8, (i / width * 2) as u8, 180, 255]).collect();
    Arc::new(crate::island::Art { pixels, width, height })
}

fn copies() -> Body {
    let mut rows = vec![
        copy(1, "221B Made-up Street, Exampletown EX4 2MP", true),
        copy(2, "https://example.com/a/rather/long/address/that/goes/on/and/on/past/the/end/of/the/row", false),
        CopyRow { small: Some(picture()), about: "Snipping Tool · 12 min".into(), words: false, ..copy(3, "Picture", false) },
        copy(4, "Milk, eggs, bread, two lemons and the good coffee", false),
        copy(5, "let total = items.iter().map(|i| i.price).sum::<f32>();", false),
        copy(6, "明日の会議は午後三時からです", false),
    ];
    rows.extend((7..30).map(|i| copy(i, &format!("Made-up words number {i}"), false)));
    Body::Copies(rows)
}

fn keys(exe: &str) -> Body {
    let mut e = Engine::new(Config::defaults());
    e.set_focus(&Focus { window: 1, exe: exe.into(), title: "x".into(), ..Focus::default() });
    let mut groups = vec![KeyGroup { title: if exe == "Code.exe" { "VS Code" } else { "Notes" }.into(), rows: e.app_shortcuts(exe), none: "Project Night Sky has no list for Notes. Its menus or its help have them.".into() }];
    groups.extend(e.own_shortcuts().into_iter().map(|g| KeyGroup { title: g.title, rows: g.rows, none: String::new() }));
    groups.push(KeyGroup { title: "Dial · Work".into(), rows: e.dial_shortcuts(), none: String::new() });
    Body::Keys(groups)
}

struct Shot {
    kind: Kind,
    m: Model,
    laid: place::Laid,
    p: super::view::Parts,
    mv: Moves,
}

impl Shot {
    fn new(kind: Kind, body: Body, form: nightsky_theme::Form) -> Self {
        let m = Model::new(body);
        let list = place::size(&m, AREA, (40.0, 116.0));
        let mut s = Self { kind, laid: place::lay(&m, list.0, list.1), p: parts(form, list), mv: Moves::new(), m };
        s.go();
        s
    }

    fn go(&mut self) {
        self.laid = place::lay(&self.m, self.p.list.w, self.p.list.h);
        self.mv.follow(&self.m, &self.laid);
    }

    fn rest(&mut self) {
        (0..200).for_each(|_| self.mv.step(0.02));
        assert!(self.mv.settled(), "nothing runs at rest");
    }

    fn size(&self, scale: f32) -> (u32, u32) {
        (((self.p.all.w + 28.0) * scale).ceil() as u32, ((self.p.all.h + 28.0) * scale).ceil() as u32)
    }

    fn draw(&self, g: &crate::island::gfx::Gfx, b: &mut Bitmaps<usize>) {
        paint(g, self.kind, if self.kind == Kind::Keys { "VS Code" } else { "" }, &self.m, &self.laid, &self.p, &self.mv, b);
    }
}

/// Over a plain ground, so light and dark both read.
fn over(pixels: &[u8], ground: [u8; 3]) -> Vec<u8> {
    pixels.chunks_exact(4).flat_map(|px| { let left = 255 - u32::from(px[3]); [0, 1, 2].map(|c| (u32::from(px[c]) + u32::from(ground[c]) * left / 255).min(255) as u8).into_iter().chain([255]) }).collect()
}

#[test]
#[ignore = "draws to pictures for a look (needs NIGHTSKY_SHOTS)"]
fn draws_the_boards_for_a_look() {
    let Ok(dir) = std::env::var("NIGHTSKY_SHOTS") else { return };
    com();
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::mem::forget(crate::island::gfx::dispatcher_queue());
    use nightsky_theme::Mode;
    for (theme, mode, ground) in [("graphite", Mode::Dark, [60, 48, 40]), ("washi", Mode::Light, [214, 206, 190]), ("bridge", Mode::Dark, [70, 40, 50])] {
        let theme_of = in_our_fonts(nightsky_theme::resolve_for(theme, &[], mode).0);
        let form = theme_of.island_form;
        for scale in [1.0f32, 2.0] {
            let shot = |name: &str, s: &Shot| {
                let (w, h) = s.size(scale);
                let mut stage = Offscreen::new(w, h, scale).unwrap();
                stage.set_theme(Arc::new(theme_of.clone()));
                let mut b = Bitmaps::new(24);
                stage.render(|g| s.draw(g, &mut b)).unwrap();
                // Its pictures have faded in by the second.
                std::thread::sleep(std::time::Duration::from_millis(350));
                let pixels = stage.render(|g| s.draw(g, &mut b)).unwrap();
                nightsky_win::image::save_png(&dir.join(format!("{name}-{theme}-{}.png", scale as u32 * 100)), &over(&pixels, ground), w, h).unwrap();
            };
            let mut s = Shot::new(Kind::Clipboard, copies(), form);
            s.m.point(1);
            s.m.set_act(Act::Pin);
            s.go();
            s.rest();
            shot("clips", &s);
            let mut s = Shot::new(Kind::Clipboard, copies(), form);
            "zebra".chars().for_each(|c| _ = s.m.add(c));
            s.go();
            s.rest();
            shot("clips-none", &s);
            let mut s = Shot::new(Kind::Keys, keys("Code.exe"), form);
            s.rest();
            shot("keys", &s);
            "ctrl shift".chars().for_each(|c| _ = s.m.add(c));
            s.m.step(true, false);
            s.go();
            s.rest();
            shot("keys-found", &s);
        }
        // Frame by frame: it opens, then the highlight goes down two rows.
        let mut s = Shot::new(Kind::Clipboard, copies(), form);
        let (w, h) = s.size(1.0);
        let mut stage = Offscreen::new(w, h, 1.0).unwrap();
        stage.set_theme(Arc::new(theme_of.clone()));
        let mut b = Bitmaps::new(24);
        let mut frames = Vec::new();
        for i in 0..12 {
            if i == 7 {
                s.m.step(true, false);
                s.m.step(true, false);
                s.go();
            }
            frames.push(over(&stage.render(|g| s.draw(g, &mut b)).unwrap(), ground));
            s.mv.step(if i < 6 { 0.02 } else { 0.016 });
            if i == 6 { s.rest(); }
        }
        let wide = w * 4;
        let mut strip = vec![0u8; (wide * h * 3 * 4) as usize];
        for (i, f) in frames.iter().enumerate() {
            let (col, row) = (i as u32 % 4, i as u32 / 4);
            for y in 0..h {
                let to = (((row * h + y) * wide + col * w) * 4) as usize;
                let from = (y * w * 4) as usize;
                strip[to..to + (w * 4) as usize].copy_from_slice(&f[from..from + (w * 4) as usize]);
            }
        }
        nightsky_win::image::save_png(&dir.join(format!("clips-motion-{theme}.png")), &strip, wide, h * 3).unwrap();
    }
}

/// What the first frame and the ones after it take: `cargo test --release`.
#[test]
#[ignore = "measures"]
fn what_a_frame_of_a_board_costs() {
    std::mem::forget(crate::island::gfx::dispatcher_queue());
    for theme in ["graphite", "bridge"] {
        let theme_of = in_our_fonts(nightsky_theme::resolve_for(theme, &[], nightsky_theme::Mode::Dark).0);
        for (scale, motion) in [(1.0f32, false), (1.0, true), (2.0, false), (2.0, true)] {
            for (name, kind, body) in [("clipboard", Kind::Clipboard, copies as fn() -> Body), ("sheet", Kind::Keys, || keys("Code.exe"))] {
                let began = Instant::now();
                let body = body();
                let filled = began.elapsed();
                let mut s = Shot::new(kind, body, theme_of.island_form);
                let laid = began.elapsed();
                let (w, h) = s.size(scale);
                let mut stage = if motion { Offscreen::for_motion(w, h, scale) } else { Offscreen::new(w, h, scale) }.unwrap();
                stage.set_theme(Arc::new(theme_of.clone()));
                let mut b = Bitmaps::new(24);
                let made = began.elapsed();
                stage.finish(|g| s.draw(g, &mut b)).unwrap();
                let first = began.elapsed();
                let mut frames: Vec<f64> = (0..60)
                    .map(|i| {
                        if i % 10 == 0 { s.m.step(true, true); s.go(); }
                        s.mv.step(1.0 / 120.0);
                        let at = Instant::now();
                        stage.finish(|g| s.draw(g, &mut b)).unwrap();
                        at.elapsed().as_secs_f64() * 1000.0
                    })
                    .collect();
                frames.sort_by(f64::total_cmp);
                let mut plate: Vec<f64> = (0..20)
                    .map(|_| {
                        let at = Instant::now();
                        let r = crate::island::gfx::rect(s.p.all.x, s.p.all.y, s.p.all.w, s.p.all.h);
                        stage.finish(|g| { g.begin(); crate::island::form::plate(g, g.theme.island_form, r, 1.0); }).unwrap();
                        at.elapsed().as_secs_f64() * 1000.0
                    })
                    .collect();
                plate.sort_by(f64::total_cmp);
                println!("{name} {theme} {}% motion {motion}: plate alone {:.2} ms; filled {:.1} ms, laid out {:.1}, graphics {:.1}, first frame {:.1}, all {:.1} ms; then {:.2} ms a frame, {:.2} at worst ({w}x{h})", scale * 100.0, plate[10], filled.as_secs_f64() * 1e3, (laid - filled).as_secs_f64() * 1e3, (made - laid).as_secs_f64() * 1e3, (first - made).as_secs_f64() * 1e3, first.as_secs_f64() * 1e3, frames[30], frames[59]);
            }
        }
    }
}
