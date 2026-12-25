//! Each theme's signature on the wheel: weather over the disc, an ornament round
//! the screen, the way a name changes, and a few flourishes of its own. All of it
//! takes its colours from the theme. Calm motion keeps it still, and each draws a
//! small, fixed amount: particles are placed from their number and the clock, so
//! nothing is kept between frames.

use nightsky_theme::{Atmosphere, Centre, Digits, Theme};

use super::gfx::{Gfx, rect};
use super::kit::{BLACK, Draw, at, clamp01, ease_out};

/// The disc's radius, which weather stays inside.
const DISC: f32 = 258.0;
/// Where the ornament sits: over the mechanism, between the screen and the plates.
const INNER: f32 = 112.0;
const OUTER: f32 = 138.0;

/// The same number for the same `i` and `salt`, spread over 0..1.
pub(super) fn rnd(i: u32, salt: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x & 0x00FF_FFFF) as f32 / 16_777_216.0
}

fn inside(x: f32, y: f32) -> bool {
    x * x + y * y < DISC * DISC
}

/// Weather over the disc. `t` is milliseconds since the wheel opened.
pub(super) fn atmosphere(d: &Draw, kind: Atmosphere, t: f32, a: f32) {
    let g = d.g;
    let span = 2.0 * DISC;
    let wrap = |v: f32| v.rem_euclid(span) - DISC;
    match kind {
        Atmosphere::None => {}
        Atmosphere::Rain => {
            for i in 0..72 {
                let speed = 0.75 + 0.5 * rnd(i, 3);
                let x0 = rnd(i, 1) * span - DISC;
                let y = wrap(rnd(i, 2) * span + t * speed);
                let x = wrap(x0 - t * speed * 0.18 + DISC);
                if inside(x, y) {
                    let len = 14.0 + 12.0 * rnd(i, 4);
                    g.line((x, y), (x - len * 0.2, y - len), d.p.cool, (0.18 + 0.22 * rnd(i, 5)) * a, 1.0);
                }
            }
        }
        Atmosphere::Dust => {
            for i in 0..56 {
                let x = wrap(rnd(i, 1) * span + t * (0.012 + 0.02 * rnd(i, 3)));
                let y = rnd(i, 2) * span - DISC + (t / 900.0 + i as f32).sin() * 6.0;
                if inside(x, y) {
                    let r = 0.8 + 1.4 * rnd(i, 4);
                    d.disc(x, y, r, d.p.accent, (0.15 + 0.3 * rnd(i, 5)) * a);
                }
            }
        }
        Atmosphere::Ash => {
            for i in 0..44 {
                let y = wrap(rnd(i, 2) * span + t * (0.025 + 0.03 * rnd(i, 3)));
                let x = rnd(i, 1) * span - DISC + (t / 700.0 + i as f32 * 1.7).sin() * 9.0;
                if inside(x, y) {
                    let r = 1.0 + 1.8 * rnd(i, 4);
                    d.disc(x, y, r, d.p.soft, (0.18 + 0.25 * rnd(i, 5)) * a);
                }
            }
        }
        Atmosphere::Embers => {
            for i in 0..40 {
                let y = wrap(rnd(i, 2) * span - t * (0.05 + 0.07 * rnd(i, 3)));
                let x = rnd(i, 1) * span - DISC + (t / 500.0 + i as f32).sin() * 7.0;
                if inside(x, y) {
                    let flicker = 0.5 + 0.5 * (t / 90.0 + i as f32 * 2.3).sin();
                    let colour = if i % 3 == 0 { d.p.accent } else { d.p.signal };
                    d.disc(x, y, 1.0 + 1.3 * rnd(i, 4), colour, (0.25 + 0.45 * flicker) * a);
                }
            }
        }
        Atmosphere::Leaves => {
            for i in 0..18 {
                let y = wrap(rnd(i, 2) * span + t * (0.03 + 0.03 * rnd(i, 3)));
                let x = rnd(i, 1) * span - DISC + (t / 800.0 + i as f32).sin() * 14.0;
                if !inside(x, y) {
                    continue;
                }
                let turn = t / (600.0 + 500.0 * rnd(i, 4)) + i as f32;
                let (w, h) = (6.0 * turn.cos().abs().max(0.25), 3.0);
                let (s, c) = (turn.sin(), turn.cos());
                let leaf = [(-w, 0.0), (0.0, -h), (w, 0.0), (0.0, h)].map(|(px, py)| (x + px * c - py * s, y + px * s + py * c));
                if let Some(shape) = g.polygon(&leaf) {
                    g.fill(&shape, if i % 2 == 0 { d.p.tone_a } else { d.p.tone_b }, 0.55 * a);
                }
            }
        }
    }
}

/// The ornament round the screen. `spin` is degrees turned so far (0 when calm).
pub(super) fn centre(d: &Draw, style: Centre, spin: f32, open: f32, a: f32) {
    let mid = (INNER + OUTER) / 2.0;
    match style {
        Centre::Plain => {}
        Centre::Iris => {
            for (r, w) in [(INNER + 2.0, 1.0), (mid, 1.5), (OUTER - 2.0, 1.0)] {
                d.ring(0.0, 0.0, r, d.p.cool, 0.45 * a, w);
            }
            for k in 0..72 {
                let deg = k as f32 * 5.0 + spin * 0.4;
                let long = if k % 6 == 0 { 9.0 } else { 4.0 };
                d.g.line(at(OUTER - 3.0 - long, deg), at(OUTER - 3.0, deg), d.p.accent, 0.5 * a, 1.0);
            }
        }
        Centre::Accretion => {
            d.ring(0.0, 0.0, mid, d.p.accent, 0.35 * a, 12.0);
            d.arc(mid, 200.0 + spin, 340.0 + spin, d.p.ink, 0.55 * a, 3.0);
            d.arc(mid + 7.0, 20.0 + spin * 0.6, 120.0 + spin * 0.6, d.p.tone_b, 0.35 * a, 1.5);
            d.ring(0.0, 0.0, INNER, BLACK, 0.6 * a, 3.0);
        }
        Centre::Shield => {
            // The bands sweep round as the wheel opens.
            let sweep = 360.0 * ease_out(open);
            for (r, w, rgb) in [(INNER + 3.0, 6.0, d.p.tone_a), (mid, 6.0, d.p.tone_b), (OUTER - 3.0, 4.0, d.p.tone_c)] {
                d.arc(r, -90.0, -90.0 + sweep, rgb, 0.6 * a, w);
            }
        }
        Centre::Halo => {
            let mut r = INNER;
            while r <= OUTER {
                let near = 1.0 - ((r - mid) / (OUTER - INNER) * 2.0).abs();
                d.ring(0.0, 0.0, r, d.p.cool, 0.12 * near * a, 3.0);
                r += 2.0;
            }
            d.ring(0.0, 0.0, mid, d.p.cool, 0.5 * a, 1.0);
        }
        Centre::Spiral => {
            for arm in 0..3 {
                let base = arm as f32 * 120.0 + spin;
                let points: Vec<(f32, f32)> = (0..=16).map(|s| {
                    let r = INNER + (OUTER - INNER) * s as f32 / 16.0;
                    at(r, base + s as f32 * 9.0)
                }).collect();
                for pair in points.windows(2) {
                    d.g.line(pair[0], pair[1], if arm == 0 { d.p.signal } else { d.p.accent }, 0.65 * a, 3.0);
                }
            }
        }
        Centre::Lens => {
            for k in 0..12 {
                let from = k as f32 * 30.0 + 3.0;
                d.arc(mid, from, from + 22.0, d.p.cool, 0.35 * a, 6.0);
            }
            let scan = spin * 1.5;
            d.arc(mid, scan, scan + 25.0, d.p.signal, 0.75 * a, 6.0);
            let tri = [at(OUTER - 2.0, -90.0 + scan), at(OUTER - 2.0, 30.0 + scan), at(OUTER - 2.0, 150.0 + scan)];
            if let Some(shape) = d.g.polygon(&tri) {
                d.g.stroke(&shape, d.p.cool, 0.3 * a, 1.0);
            }
        }
    }
}

/// Bands torn across the disc. `strength` is 0..1, from the wheel opening or a turn.
pub(super) fn glitch(d: &Draw, t: f32, strength: f32, a: f32) {
    if strength <= 0.0 {
        return;
    }
    let frame = (t / 45.0) as u32;
    for i in 0..7 {
        let y = rnd(i, frame) * 2.0 * DISC - DISC;
        let h = 3.0 + 12.0 * rnd(i, frame + 7);
        let shift = (rnd(i, frame + 13) - 0.5) * 40.0 * strength;
        let half = (DISC * DISC - y * y).max(0.0).sqrt();
        let colour = if i % 2 == 0 { d.p.signal } else { d.p.cool };
        d.g.fill_round(rect(-half + shift, y, 2.0 * half, h), 0.0, colour, 0.28 * strength * a);
        d.g.line((-half - shift, y), (half - shift, y), d.p.ink, 0.35 * strength * a, 1.0);
    }
}

/// Light behind the highlight, from where it was to where it is going.
pub(super) fn trail(d: &Draw, from: f32, to: f32, r: f32, a: f32) {
    if (to - from).abs() < 0.5 {
        return;
    }
    let (lo, hi) = if from < to { (from, to) } else { (to, from) };
    d.arc(r, lo, hi, d.p.cool, 0.22 * a, 10.0);
    d.arc(r, lo, hi, d.p.cool, 0.75 * a, 2.5);
}

/// Taut lines from the screen to each plate, slack once they're home.
pub(super) fn cables(d: &Draw, angles: &[f32], open: f32, from: f32, to: f32, a: f32) {
    let pull = 1.0 - clamp01(open);
    for &deg in angles {
        let (p0, p1) = (at(from, deg), at(to + 30.0 * pull, deg));
        d.g.line(p0, p1, d.p.line_strong, (0.25 + 0.6 * pull) * a, 1.5);
        d.disc(p1.0, p1.1, 2.2, d.p.bolt, a);
    }
}

/// Lines like lit veins across the disc, breathing.
pub(super) fn veins(d: &Draw, t: f32, a: f32) {
    let pulse = 0.5 + 0.5 * (t / 650.0).sin();
    for v in 0..6u32 {
        let mut deg = rnd(v, 41) * 360.0;
        let mut r = OUTER + 4.0;
        let mut last = at(r, deg);
        for s in 0..9u32 {
            r += 12.0;
            deg += (rnd(v, 50 + s) - 0.5) * 18.0;
            let next = at(r.min(DISC - 4.0), deg);
            d.g.line(last, next, d.p.tone_b, (0.12 + 0.3 * pulse) * a, 1.6);
            last = next;
        }
    }
}

/// A few pixels of hand-drawn boil, changing about eight times a second.
pub(super) fn wobble(t: f32) -> (f32, f32) {
    let step = (t / 125.0) as u32;
    ((rnd(step, 61) - 0.5) * 1.6, (rnd(step, 67) - 0.5) * 1.6)
}

/// What the name shows `since` ms after it changed, and whether a cursor follows.
pub(super) fn shown(style: Digits, label: &str, since: f32) -> (String, bool) {
    match style {
        Digits::Nixie if since < 260.0 => {
            const ROLL: &[u8] = b"0123456789";
            let shown = label
                .chars()
                .enumerate()
                .map(|(i, c)| {
                    let settles = 60.0 + i as f32 * 18.0;
                    if c.is_alphanumeric() && since < settles {
                        ROLL[((since / 35.0) as usize + i * 3) % ROLL.len()] as char
                    } else {
                        c
                    }
                })
                .collect();
            (shown, false)
        }
        Digits::Type | Digits::Sort => {
            let each = if style == Digits::Type { 28.0 } else { 18.0 };
            let n = (since / each) as usize;
            let count = label.chars().count();
            (label.chars().take(n.min(count)).collect(), style == Digits::Type && n < count + 6)
        }
        _ => (label.to_string(), false),
    }
}

/// How long the wipe that writes a name in takes, in ms.
pub(super) fn wipe_ms(style: Digits) -> f32 {
    if style == Digits::Ink { 420.0 } else { 150.0 }
}

/// Comic print dots, made once per theme: the ink's colour, spaced like newsprint.
pub(super) fn halftone(g: &Gfx, theme: &Theme) -> Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1> {
    let n = 256usize;
    let (r, gr, b) = (((theme.ink >> 16) & 0xFF) as u8, ((theme.ink >> 8) & 0xFF) as u8, (theme.ink & 0xFF) as u8);
    let mut px = vec![0u8; n * n * 4];
    let pitch = 7.0f32;
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (x as f32 - 127.5, y as f32 - 127.5);
            if dx * dx + dy * dy > 127.0 * 127.0 {
                continue;
            }
            // Dots grow towards the bottom right, as light falls from the top left.
            let size = 0.6 + 2.2 * clamp01((dx + dy + 180.0) / 360.0);
            let (cx, cy) = ((x as f32 / pitch).round() * pitch, (y as f32 / pitch).round() * pitch);
            if (x as f32 - cx).hypot(y as f32 - cy) > size {
                continue;
            }
            let alpha = 90u32;
            let i = (y * n + x) * 4;
            px[i..i + 4].copy_from_slice(&[(b as u32 * alpha / 255) as u8, (gr as u32 * alpha / 255) as u8, (r as u32 * alpha / 255) as u8, alpha as u8]);
        }
    }
    g.bitmap(&px, n as u32, n as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_particle_lands_in_the_same_place_every_frame() {
        assert_eq!(rnd(7, 3), rnd(7, 3));
        assert_ne!(rnd(7, 3), rnd(8, 3));
        assert!((0..1000).all(|i| (0.0..1.0).contains(&rnd(i, 5))));
    }

    #[test]
    fn nixie_digits_roll_then_settle_on_the_name() {
        let (rolling, _) = shown(Digits::Nixie, "Volume", 40.0);
        assert_ne!(rolling, "Volume");
        assert_eq!(shown(Digits::Nixie, "Volume", 400.0).0, "Volume");
    }

    #[test]
    fn typed_names_come_a_letter_at_a_time_behind_a_cursor() {
        assert_eq!(shown(Digits::Type, "Lock", 60.0), ("Lo".into(), true));
        assert_eq!(shown(Digits::Type, "Lock", 2000.0), ("Lock".into(), false));
        assert_eq!(shown(Digits::Plain, "Lock", 0.0), ("Lock".into(), false));
    }

    #[test]
    fn ink_writes_slower_than_the_usual_wipe() {
        assert!(wipe_ms(Digits::Ink) > wipe_ms(Digits::Plain));
    }

    // Calm motion (Motion on Calm, or on Follow Windows with Windows' effects off: both are the
    // one `calm` flag) keeps every signature off. Each test draws the theme that
    // uses one, as it is and with only that signature taken out, and wants the
    // same pixels with Calm on and different ones with it off.

    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use nightsky_engine::{WheelItem, WheelView};
    use nightsky_theme::Mode;

    use crate::island::gfx::{Offscreen, in_our_fonts};
    use crate::island::scene::Scene;
    use crate::island::{CANVAS_H, CANVAS_W, Show};

    fn wheel(index: usize) -> Show {
        let names = ["Volume", "Lock", "Sleep", "Restart", "Show desktop", "Task view", "Night light"];
        let items = names.iter().map(|n| WheelItem { label: (*n).into(), icon: "mic".into(), enabled: true, ..Default::default() }).collect();
        Show::Wheel(WheelView { title: "System".into(), items, index: Some(index), sticky: true, ..Default::default() })
    }

    /// The wheel opening, just after a notch (25 ms in, while its Detent is
    /// under way, and 50 ms in), and left alone.
    fn wheel_frames(theme: &Theme, calm: bool, now: Instant) -> Vec<Vec<u8>> {
        let theme = Arc::new(theme.clone());
        let mut stage = Offscreen::new(960, 600, 1.0).unwrap();
        stage.set_theme(theme.clone());
        let mut scene = Scene::new();
        scene.set_form(&theme);
        scene.set_calm(calm);
        scene.apply(wheel(1), now);
        let mut shots = Vec::new();
        for i in 0..=400u64 {
            let at = now + Duration::from_micros(i * 1_000_000 / 120);
            if i == 240 {
                scene.apply(wheel(2), at);
            }
            scene.step(1.0 / 120.0, at);
            if [12, 30, 60, 243, 246, 270, 400].contains(&i) {
                shots.push(stage.render(|g| scene.draw_wheel(g, at, 1.0, (0, 0))).unwrap());
            }
        }
        shots
    }

    /// The island as a notice arrives.
    fn island_frames(theme: &Theme, calm: bool, now: Instant) -> Vec<Vec<u8>> {
        let theme = Arc::new(theme.clone());
        let mut stage = Offscreen::new(CANVAS_W as u32, CANVAS_H as u32, 1.0).unwrap();
        stage.set_theme(theme.clone());
        let mut scene = Scene::new();
        scene.set_form(&theme);
        scene.set_calm(calm);
        scene.apply(Show::Notice { icon: "bell".into(), title: "Build".into(), text: "done".into() }, now);
        scene.appear();
        let mut shots = Vec::new();
        for i in 0..=90u64 {
            let at = now + Duration::from_micros(i * 1_000_000 / 120);
            scene.step(1.0 / 120.0, at);
            if [12, 36, 72].contains(&i) {
                shots.push(stage.render(|g| scene.draw(g, at)).unwrap());
            }
        }
        shots
    }

    fn calm_hides(id: &str, what: &str, off: fn(&mut Theme), frames: fn(&Theme, bool, Instant) -> Vec<Vec<u8>>) {
        // SAFETY: COM for this test thread, for drawing offscreen.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let on = in_our_fonts(nightsky_theme::resolve_for(id, &[], Mode::Dark).0);
        let mut plain = on.clone();
        off(&mut plain);
        assert_ne!(on, plain, "{id} has {what}");
        let now = Instant::now();
        let (with, without) = (frames(&on, true, now), frames(&plain, true, now));
        for (n, (a, b)) in with.iter().zip(&without).enumerate() {
            let wrong: Vec<_> = a.chunks(4).zip(b.chunks(4)).enumerate().filter(|(_, (p, q))| p != q).collect();
            let some: Vec<_> = wrong.iter().take(6).map(|(i, (p, q))| format!("({}, {}) {p:?} not {q:?}", i % 960, i / 960)).collect();
            assert!(wrong.is_empty(), "{id}: {what} shows with Calm wheels on, in frame {n}: {} pixels, {}", wrong.len(), some.join(", "));
        }
        assert!(frames(&on, false, now) != frames(&plain, false, now), "{id}: {what} shows when Calm wheels is off");
    }

    /// Weather, veins and a boil keep moving on a wheel left alone. It rests
    /// all the same, drawn from its still pictures with what moves over them,
    /// and looks as it does drawn whole.
    #[test]
    fn a_lively_wheel_rests_on_its_pictures_and_looks_the_same() {
        // SAFETY: COM for this test thread, for drawing offscreen.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        for id in ["off-world", "rampart", "undercity", "wildmetal", "halftone"] {
            let theme = Arc::new(in_our_fonts(nightsky_theme::resolve_for(id, &[], Mode::Dark).0));
            let now = Instant::now();
            let at = now + Duration::from_secs(3);
            let shots = |whole: bool| {
                let mut stage = Offscreen::new(960, 600, 1.0).unwrap();
                stage.set_theme(theme.clone());
                let mut scene = Scene::new();
                scene.set_form(&theme);
                if whole {
                    scene.draw_whole();
                }
                scene.apply(wheel(1), now);
                for i in 0..360u64 {
                    scene.step(1.0 / 120.0, now + Duration::from_micros(i * 1_000_000 / 120));
                }
                assert!(scene.idling(at), "{id} rests");
                let mut draw = |when| stage.render(|g| scene.draw_wheel(g, when, 1.0, (0, 0))).unwrap();
                let shots = (draw(at), draw(at), draw(at + Duration::from_millis(250)));
                assert!(scene.idle_frame() < 1.0 / 12.0, "{id} is drawn smoothly at rest");
                shots
            };
            let (first, kept, later) = shots(false);
            assert!(first == kept, "{id}: the pictures draw the same frame again");
            assert!(kept != later, "{id}: what moves keeps moving at rest");
            let (whole, ..) = shots(true);
            let most = kept.iter().zip(&whole).map(|(p, q)| p.abs_diff(*q)).max().unwrap_or(0);
            let mean = kept.iter().zip(&whole).map(|(p, q)| f64::from(p.abs_diff(*q))).sum::<f64>() / kept.len() as f64;
            if theme.wobble {
                // The boil moves the pictures by part of a pixel, which softens
                // their edges a little.
                assert!(mean < 1.0, "{id}: at rest it's {mean:.2} levels from the wheel drawn whole, on average");
            } else {
                // Pictures are drawn on their own and then laid down, which rounds
                // edges a few levels differently, as on any wheel at rest.
                assert!(most <= 8, "{id}: at rest it's up to {most} levels from the wheel drawn whole");
            }
        }
    }

    /// A wheel that opens on a long name shows all of it, however its theme
    /// brings names in: typed, sorted or inked.
    #[test]
    fn a_long_name_is_whole_on_a_wheel_that_opened_on_it() {
        // SAFETY: COM for this test thread, for drawing offscreen.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let long = "The Witcher 3: Wild Hunt — Remastered Edition";
        let items = vec![
            WheelItem { label: "Lock".into(), icon: "mic".into(), enabled: true, ..Default::default() },
            WheelItem { label: long.into(), icon: "mic".into(), enabled: true, ..Default::default() },
        ];
        let view = Show::Wheel(WheelView { title: "Games".into(), items, index: Some(1), sticky: true, ..Default::default() });
        for id in ["mother", "refinement", "ledger"] {
            let theme = in_our_fonts(nightsky_theme::resolve_for(id, &[], Mode::Dark).0);
            let mut plain = theme.clone();
            plain.digits = Digits::Plain;
            let now = Instant::now();
            let shot = |theme: &Theme| {
                let theme = Arc::new(theme.clone());
                let mut stage = Offscreen::new(960, 600, 1.0).unwrap();
                stage.set_theme(theme.clone());
                let mut scene = Scene::new();
                scene.set_form(&theme);
                scene.apply(view.clone(), now);
                for i in 0..360u64 {
                    scene.step(1.0 / 120.0, now + Duration::from_micros(i * 1_000_000 / 120));
                }
                stage.render(|g| scene.draw_wheel(g, now + Duration::from_secs(3), 1.0, (0, 0))).unwrap()
            };
            assert!(shot(&theme) == shot(&plain), "{id}: the name is whole, as plain figures show it");
        }
    }

    #[test]
    fn calm_wheels_keeps_the_weather_off() {
        for id in ["off-world", "lensing", "rampart", "spiral", "wildmetal"] {
            calm_hides(id, "weather", |t| t.atmosphere = Atmosphere::None, wheel_frames);
        }
    }

    #[test]
    fn calm_wheels_keeps_the_centre_ornament_off() {
        for id in ["off-world", "lensing", "vanguard", "positron", "spiral", "wildmetal"] {
            calm_hides(id, "a centre ornament", |t| t.centre = Centre::Plain, wheel_frames);
        }
    }

    #[test]
    fn calm_wheels_shows_names_in_plain_figures() {
        for id in ["divergence", "mother", "refinement", "ledger"] {
            calm_hides(id, "its own digits", |t| t.digits = Digits::Plain, wheel_frames);
        }
    }

    #[test]
    fn calm_wheels_keeps_glitch_tears_off() {
        calm_hides("glitch", "glitch tears", |t| t.glitch = false, wheel_frames);
    }

    #[test]
    fn calm_wheels_keeps_light_trails_off() {
        calm_hides("grid", "light trails", |t| t.trails = false, wheel_frames);
    }

    #[test]
    fn calm_wheels_keeps_cables_off() {
        calm_hides("rampart", "cables", |t| t.cables = false, wheel_frames);
    }

    #[test]
    fn calm_wheels_keeps_print_dots_off() {
        calm_hides("halftone", "print dots", |t| t.halftone = 0.0, wheel_frames);
    }

    #[test]
    fn calm_wheels_keeps_the_wobble_off() {
        calm_hides("halftone", "a wobble", |t| t.wobble = false, wheel_frames);
    }

    #[test]
    fn calm_wheels_keeps_veins_off() {
        calm_hides("undercity", "veins", |t| t.veins = false, wheel_frames);
    }

    /// Vanguard marks each plate in its own team colour. It's a colour, not a
    /// signature that moves, so Calm wheels keeps it too.
    #[test]
    fn each_plate_wears_its_slots_colour_calm_or_not() {
        // SAFETY: COM for this test thread, for drawing offscreen.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let on = in_our_fonts(nightsky_theme::resolve_for("vanguard", &[], Mode::Dark).0);
        assert!(on.slot_palette.len() >= 9, "a colour for each of the System wheel's nine slots");
        let mut plain = on.clone();
        plain.slot_palette.clear();
        let now = Instant::now();
        for calm in [false, true] {
            assert!(wheel_frames(&on, calm, now) != wheel_frames(&plain, calm, now), "the slots' colours show, calm {calm}");
        }
        // A palette of the colours plates had before draws as before.
        let mut same = plain.clone();
        same.slot_palette = vec![on.tone_c];
        same.tone_a = on.tone_c;
        let mut before = plain.clone();
        before.tone_a = on.tone_c;
        assert!(wheel_frames(&same, false, now) == wheel_frames(&before, false, now));
    }

    #[test]
    fn calm_wheels_keeps_the_comet_off() {
        calm_hides("dusk", "a comet", |t| t.comet = false, island_frames);
    }
}
