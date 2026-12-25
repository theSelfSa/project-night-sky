//! A wallpaper as the screen shows it, small: Project Night Sky's own decode of the
//! picture (never a capture of the screen) drawn into a canvas of the
//! screen's shape, through the same fit Windows uses (`wall::fit`), so what's
//! read from it lines up with what's on screen: Fill's crop, Fit's bars,
//! Span's share. And a cutout laid out the same way.

use crate::wall::fit::Place;

/// The canvas's long side, in pixels.
pub const CANVAS_LONG: u32 = 640;
/// Its sides are whole numbers of this many.
const STEP: u32 = 4;

/// The canvas size for a screen of `w` × `h`: its shape, `CANVAS_LONG` on
/// the long side, a whole number of [`STEP`]s each way.
pub fn canvas_size(w: f32, h: f32) -> (u32, u32) {
    let long = w.max(h).max(1.0);
    let k = CANVAS_LONG as f32 / long;
    let snap = |v: f32| (((v * k) / STEP as f32).round().max(1.0) as u32) * STEP;
    (snap(w), snap(h))
}

/// The size worth decoding a picture at, for a screen of `screen` size
/// whose canvas is `canvas`: what the placed picture covers on the canvas,
/// never more than the picture itself.
pub fn decode_size(place: &Place, picture: (u32, u32), screen: (f32, f32), canvas: (u32, u32)) -> (u32, u32) {
    let k = canvas.0 as f64 / f64::from(screen.0.max(1.0));
    let w = (place.dst.w * k).round().clamp(1.0, f64::from(picture.0.max(1)));
    let h = (place.dst.h * k).round().clamp(1.0, f64::from(picture.1.max(1)));
    (w as u32, h as u32)
}

/// Draws `pixels` (BGRA, `pw` × `ph`, the picture decoded at any size) as
/// the screen shows it into a canvas of `canvas` size: `place` is where the
/// picture lands on a screen of `screen` size; `fill` shows where it doesn't.
pub fn canvas(pixels: &[u8], pw: u32, ph: u32, place: &Place, screen: (f32, f32), canvas: (u32, u32), fill: u32) -> Vec<u8> {
    let (cw, ch) = canvas;
    let mut out = vec![0u8; (cw * ch * 4) as usize];
    let (sx, sy) = (f64::from(screen.0) / f64::from(cw), f64::from(screen.1) / f64::from(ch));
    let d = place.dst;
    let fill_px = [(fill & 0xFF) as u8, ((fill >> 8) & 0xFF) as u8, ((fill >> 16) & 0xFF) as u8, 255];
    for y in 0..ch {
        let screen_y = (f64::from(y) + 0.5) * sy;
        for x in 0..cw {
            let screen_x = (f64::from(x) + 0.5) * sx;
            let (mut u, mut v) = ((screen_x - d.x) / d.w.max(1e-9), (screen_y - d.y) / d.h.max(1e-9));
            if place.tile {
                u = u.rem_euclid(1.0);
                v = v.rem_euclid(1.0);
            }
            let at = ((y * cw + x) * 4) as usize;
            if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) && pw > 0 && ph > 0 {
                let px = ((u * f64::from(pw)) as u32).min(pw - 1);
                let py = ((v * f64::from(ph)) as u32).min(ph - 1);
                let from = ((py * pw + px) * 4) as usize;
                if let Some(src) = pixels.get(from..from + 4) {
                    out[at..at + 4].copy_from_slice(src);
                    out[at + 3] = 255;
                    continue;
                }
            }
            out[at..at + 4].copy_from_slice(&fill_px);
        }
    }
    out
}

/// A cutout's mask (`alpha`, `mw` × `mh`, the picture's own shape) laid
/// out as the screen shows the picture (`place`, on a screen of `screen`
/// size), as each cell's share of subject (0–1): 3 × 3 samples a cell.
pub fn mask_cells(alpha: &[u8], mw: u32, mh: u32, place: &Place, screen: (f32, f32), cols: usize, rows: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; cols * rows];
    if mw == 0 || mh == 0 || alpha.len() < (mw * mh) as usize {
        return out;
    }
    let (cw, ch) = (f64::from(screen.0) / cols as f64, f64::from(screen.1) / rows as f64);
    let d = place.dst;
    for cy in 0..rows {
        for cx in 0..cols {
            let mut sum = 0.0f32;
            for sy in 0..3 {
                for sx in 0..3 {
                    let x = (cx as f64 + (f64::from(sx) + 0.5) / 3.0) * cw;
                    let y = (cy as f64 + (f64::from(sy) + 0.5) / 3.0) * ch;
                    let (mut u, mut v) = ((x - d.x) / d.w.max(1e-9), (y - d.y) / d.h.max(1e-9));
                    if place.tile {
                        u = u.rem_euclid(1.0);
                        v = v.rem_euclid(1.0);
                    }
                    if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                        let px = ((u * f64::from(mw)) as u32).min(mw - 1);
                        let py = ((v * f64::from(mh)) as u32).min(mh - 1);
                        sum += f32::from(alpha[(py * mw + px) as usize]) / 255.0;
                    }
                }
            }
            out[cy * cols + cx] = sum / 9.0;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wall::fit::{self, Fit};

    #[test]
    fn a_mask_lines_up_with_the_screen_through_fill_fit_and_span() {
        // A 200 × 100 picture whose right half is the subject.
        let (mw, mh) = (200u32, 100u32);
        let alpha: Vec<u8> = (0..mh).flat_map(|_| (0..mw).map(|x| if x >= 100 { 255 } else { 0 })).collect();
        let screen = fit::Rect::new(0.0, 0.0, 1000.0, 1000.0);
        let at = |cells: &[f32], cols: usize, x: usize, y: usize| cells[y * cols + x];
        // Fill: the picture is cut at its sides; the subject is the right half.
        let fill = fit::place(Fit::Fill, (mw, mh), screen, &[]);
        let c = mask_cells(&alpha, mw, mh, &fill, (1000.0, 1000.0), 10, 10);
        assert_eq!((at(&c, 10, 2, 5), at(&c, 10, 7, 5)), (0.0, 1.0));
        assert!(c.iter().all(|v| *v == 0.0 || *v == 1.0), "the edge falls between cells");
        // Fit: bars above and below are no subject.
        let fitted = fit::place(Fit::Fit, (mw, mh), screen, &[]);
        let c = mask_cells(&alpha, mw, mh, &fitted, (1000.0, 1000.0), 10, 10);
        assert_eq!((at(&c, 10, 7, 0), at(&c, 10, 7, 5), at(&c, 10, 7, 9)), (0.0, 1.0, 0.0));
        assert_eq!(at(&c, 10, 2, 5), 0.0);
        // Span over two screens side by side: the left screen sees the
        // picture's left half (no subject), the right screen its right half.
        let (left, right) = (fit::Rect::new(0.0, 0.0, 1000.0, 1000.0), fit::Rect::new(1000.0, 0.0, 1000.0, 1000.0));
        let all = [left, right];
        let on_left = mask_cells(&alpha, mw, mh, &fit::place(Fit::Span, (mw, mh), left, &all), (1000.0, 1000.0), 10, 10);
        let on_right = mask_cells(&alpha, mw, mh, &fit::place(Fit::Span, (mw, mh), right, &all), (1000.0, 1000.0), 10, 10);
        assert!(on_left.iter().all(|v| *v == 0.0), "no subject on the left screen");
        assert!(on_right.iter().all(|v| *v == 1.0), "all subject on the right one");
        // A broken mask is no subject.
        assert!(mask_cells(&[], 0, 0, &fill, (1000.0, 1000.0), 4, 4).iter().all(|v| *v == 0.0));
    }

    #[test]
    fn the_canvas_follows_fill_fit_and_span() {
        // A picture half red (left), half green, twice as wide as the screen's shape.
        let (pw, ph) = (400, 100);
        let pic: Vec<u8> = (0..ph).flat_map(|_| (0..pw).flat_map(|x| if x < pw / 2 { [0, 0, 255, 255] } else { [0, 255, 0, 255] })).collect();
        let screen = fit::Rect::new(0.0, 0.0, 1600.0, 1000.0);
        let size = canvas_size(1600.0, 1000.0);
        let at = |c: &[u8], x: u32, y: u32| { let i = ((y * size.0 + x) * 4) as usize; (c[i], c[i + 1], c[i + 2]) };
        // Fill: covers, cut at the sides; the middle column is the seam.
        let fill = canvas(&pic, pw, ph, &fit::place(Fit::Fill, (pw, ph), screen, &[screen]), (1600.0, 1000.0), size, 0x000000);
        assert_eq!(at(&fill, 2, 2), (0, 0, 255));
        assert_eq!(at(&fill, size.0 - 3, size.1 - 3), (0, 255, 0));
        // Fit: bars of the fill colour above and below.
        let fitted = canvas(&pic, pw, ph, &fit::place(Fit::Fit, (pw, ph), screen, &[screen]), (1600.0, 1000.0), size, 0x0000FF);
        assert_eq!(at(&fitted, size.0 / 2, 2), (255, 0, 0), "a bar of the fill colour (blue, as BGR)");
        // Span over two screens: the right screen shows only the green half.
        let right = fit::Rect::new(1600.0, 0.0, 1600.0, 1000.0);
        let span = canvas(&pic, pw, ph, &fit::place(Fit::Span, (pw, ph), right, &[screen, right]), (1600.0, 1000.0), size, 0);
        assert_eq!(at(&span, 4, size.1 / 2), (0, 255, 0));
    }

    #[test]
    fn decoding_asks_only_for_what_the_canvas_shows() {
        let screen = fit::Rect::new(0.0, 0.0, 2560.0, 1600.0);
        let p = fit::place(Fit::Fill, (7680, 4320), screen, &[screen]);
        let size = decode_size(&p, (7680, 4320), (2560.0, 1600.0), canvas_size(2560.0, 1600.0));
        assert!(size.1 == 400 && size.0 > 640, "{size:?}");
    }
}
