//! A wallpaper as widgets see it: a small grid of colours, how busy each
//! part is, its strong colours, and the scenery widgets can stand behind.

use crate::colour::{Rgb, hsl, lum};
use crate::{Rect, clamp};

pub const COLS: usize = 160;
pub const ROWS: usize = 100;
const N: usize = COLS * ROWS;

/// A strong colour of the picture: its hue and saturation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swatch {
    pub hue: f32,
    pub sat: f32,
}

/// The whole screen's wallpaper, as it lands on the screen.
#[derive(Clone, Debug)]
pub struct Picture {
    /// Changes when the picture does.
    pub key: String,
    pub colour: Vec<Rgb>,
    /// The square root of each cell's luminance (nearer to how light it looks).
    pub light: Vec<f32>,
    pub busy: Vec<f32>,
    /// Up to five strong colours, the strongest first.
    pub swatches: Vec<Swatch>,
    /// The picture's main hue and its saturation.
    pub hue: f32,
    pub sat: f32,
    /// It has no strong colour.
    pub dull: bool,
    /// How much of each cell the scenery covers, if the picture has some.
    pub front: Option<Vec<f32>>,
    /// It moves: only a still of it was read.
    pub live: bool,
}

impl Picture {
    /// From `COLS` × `ROWS` colours, row by row.
    pub fn read(key: &str, colour: Vec<Rgb>) -> Self {
        debug_assert_eq!(colour.len(), N);
        let light: Vec<f32> = colour.iter().map(|c| lum(*c).sqrt()).collect();
        let mut busy = vec![0.0; N];
        // How strongly each 15° of hue shows, its hue and its saturation.
        let mut bins = [[0.0f32; 3]; 24];
        for c in &colour {
            let (h, s, l) = hsl(*c);
            let k = s * s * (1.0 - (2.0 * l - 1.0).abs()).max(0.0).powf(0.6);
            let b = &mut bins[(h / 15.0) as usize % 24];
            b[0] += k;
            b[1] += h * k;
            b[2] += s * k;
        }
        for y in 1..ROWS - 1 {
            for x in 1..COLS - 1 {
                let i = y * COLS + x;
                busy[i] = [i + 1, i + COLS, i - 1, i - COLS].iter().map(|j| (light[i] - light[*j]).abs()).sum();
            }
        }
        let mut order: Vec<usize> = (0..24).collect();
        order.sort_by(|a, b| bins[*b][0].total_cmp(&bins[*a][0]));
        let most = bins[order[0]][0];
        let mut kept: Vec<usize> = Vec::new();
        for i in order {
            let k = bins[i][0];
            let apart = |j: &usize| i.abs_diff(*j).min(24 - i.abs_diff(*j)) > 1;
            if kept.len() < 5 && k > most * 0.03 && k > 3.0 && kept.iter().all(apart) {
                kept.push(i);
            }
        }
        let swatches = kept.iter().map(|i| Swatch { hue: bins[*i][1] / bins[*i][0], sat: clamp(bins[*i][2] / bins[*i][0] * 1.05, 0.35, 0.9) }).collect();
        // The main hue counts its neighbours in, so one split over two bins still wins.
        let with = |i: usize| bins[i][0] + 0.5 * (bins[(i + 1) % 24][0] + bins[(i + 23) % 24][0]);
        let main = (0..24).max_by(|a, b| with(*a).total_cmp(&with(*b))).map_or([0.0; 3], |i| bins[i]);
        let all: f32 = bins.iter().map(|b| b[0]).sum();
        let per = |v: f32| if main[0] > 0.0 { v / main[0] } else { 0.0 };
        Self { key: key.into(), light, busy, swatches, hue: per(main[1]), sat: per(main[2]), dull: all / (N as f32) < 0.012, colour, front: None, live: false }
    }

    /// From BGRA pixels of the screen's shape, averaged into the grid.
    pub fn from_pixels(key: &str, px: &[u8], w: u32, h: u32) -> Self {
        let (w, h) = (w as usize, h as usize);
        if w == 0 || h == 0 || px.len() < w * h * 4 {
            return Self::flat([24.0, 22.0, 30.0]);
        }
        let mut colour = Vec::with_capacity(N);
        for y in 0..ROWS {
            let (y0, y1) = span(y, ROWS, h);
            for x in 0..COLS {
                let (x0, x1) = span(x, COLS, w);
                let mut sum = [0u32; 3];
                for j in y0..y1 {
                    for p in px[(j * w + x0) * 4..(j * w + x1) * 4].chunks_exact(4) {
                        sum[0] += u32::from(p[2]);
                        sum[1] += u32::from(p[1]);
                        sum[2] += u32::from(p[0]);
                    }
                }
                let n = ((y1 - y0) * (x1 - x0)) as f32;
                colour.push(sum.map(|v| v as f32 / n));
            }
        }
        Self::read(key, colour)
    }

    /// Its darkest and lightest, but for the few cells past them.
    pub fn range(&self) -> (Rgb, Rgb) {
        let mut order: Vec<usize> = (0..N).collect();
        order.sort_by(|a, b| self.light[*a].total_cmp(&self.light[*b]));
        (self.colour[order[N / 50]], self.colour[order[N - 1 - N / 50]])
    }

    /// One colour all over: before the wallpaper is read, or when it can't be.
    pub fn flat(c: Rgb) -> Self {
        Self::read("flat", vec![c; N])
    }

    /// The scenery: how much of each cell it covers, from a mask of any size.
    pub fn with_front(mut self, mask: &[f32], cols: usize, rows: usize) -> Self {
        if cols == 0 || rows == 0 || mask.len() < cols * rows {
            return self;
        }
        let front: Vec<f32> = (0..N).map(|i| mask[(i / COLS * rows / ROWS) * cols + i % COLS * cols / COLS]).collect();
        self.front = front.iter().any(|v| *v > 0.5).then_some(front);
        self
    }

    /// The cells `r` lies on, in a scene of `size`.
    pub fn cells(r: &Rect, size: (f32, f32)) -> impl Iterator<Item = usize> + Clone + use<> {
        let at = |v: f32, all: f32, n: usize| clamp(v / all.max(1.0) * n as f32, 0.0, n as f32);
        let x0 = (at(r.x, size.0, COLS).floor() as usize).min(COLS - 1);
        let y0 = (at(r.y, size.1, ROWS).floor() as usize).min(ROWS - 1);
        let x1 = (at(r.right(), size.0, COLS).ceil() as usize).max(x0 + 1);
        let y1 = (at(r.bottom(), size.1, ROWS).ceil() as usize).max(y0 + 1);
        (y0..y1).flat_map(move |y| (x0..x1).map(move |x| y * COLS + x))
    }
}

/// The pixels cell `i` of `n` takes of `all`: at least one.
fn span(i: usize, n: usize, all: usize) -> (usize, usize) {
    let a = (i * all / n).min(all - 1);
    (a, ((i + 1) * all / n).clamp(a + 1, all))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_red_and_blue_picture_has_two_strong_colours() {
        let p = Picture::read("t", (0..N).map(|i| if i % COLS < 100 { [200.0, 40.0, 40.0] } else { [40.0, 60.0, 200.0] }).collect());
        assert_eq!(p.swatches.len(), 2);
        assert!(!p.dull && (p.hue < 20.0 || p.hue > 340.0), "{}", p.hue);
        assert!(p.busy[50 * COLS + 99] > 0.02 && p.busy[50 * COLS + 20] < 1e-3);
    }

    #[test]
    fn grey_is_dull_and_odd_sizes_are_read() {
        let p = Picture::flat([120.0; 3]);
        assert!(p.dull && p.swatches.is_empty());
        for (w, h) in [(1u32, 1u32), (37, 900), (640, 400), (0, 9)] {
            let p = Picture::from_pixels("t", &vec![90; (w * h * 4) as usize], w, h);
            assert_eq!(p.colour.len(), N);
        }
        assert_eq!(Picture::from_pixels("t", &[1, 2], 9, 9).colour.len(), N, "too few pixels");
    }

    #[test]
    fn cells_stay_on_the_grid() {
        for r in [Rect::new(-50.0, -50.0, 20.0, 20.0), Rect::new(1590.0, 995.0, 90.0, 90.0), Rect::new(0.0, 0.0, 1600.0, 1000.0)] {
            let c: Vec<usize> = Picture::cells(&r, (1600.0, 1000.0)).collect();
            assert!(!c.is_empty() && c.iter().all(|i| *i < N), "{r:?}");
        }
        assert_eq!(Picture::cells(&Rect::new(0.0, 0.0, 1600.0, 1000.0), (1600.0, 1000.0)).count(), N);
    }
}
