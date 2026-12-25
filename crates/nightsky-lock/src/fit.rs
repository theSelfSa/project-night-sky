//! The wallpaper as it lies on a screen: filling it, its middle in the middle.

use nightsky_lockart::Pixels;

/// The size a `w` x `h` picture has when it just fills `screen`.
pub fn filling((w, h): (u32, u32), screen: (u32, u32)) -> (u32, u32) {
    let (w, h) = (f64::from(w.max(1)), f64::from(h.max(1)));
    let by = (f64::from(screen.0) / w).max(f64::from(screen.1) / h);
    (((w * by).round() as u32).max(screen.0), ((h * by).round() as u32).max(screen.1))
}

/// The middle of a picture, in `screen`'s shape and at most its size.
pub fn middle(from: &Pixels, screen: (u32, u32)) -> Option<Pixels> {
    if !from.sound() || screen.0 == 0 || screen.1 == 0 {
        return None;
    }
    // A picture smaller than the screen gives as much as it has.
    let by = (f64::from(from.w) / f64::from(screen.0)).min(f64::from(from.h) / f64::from(screen.1)).min(1.0);
    let part = |n: u32, most: u32| ((f64::from(n) * by).round() as u32).clamp(1, most);
    let (w, h) = (part(screen.0, from.w), part(screen.1, from.h));
    let (x, y) = ((from.w - w) as usize / 2, (from.h - h) as usize / 2);
    let (row, wide) = (from.w as usize * 4, w as usize * 4);
    let bgra = from.bgra.chunks_exact(row).skip(y).take(h as usize).flat_map(|r| &r[x * 4..x * 4 + wide]).copied().collect();
    Some(Pixels { w, h, bgra })
}

/// A picture stretched to `to`, smoothly: a cutout made smaller than its
/// picture must lie on it exactly.
pub fn stretched(from: &Pixels, to: (u32, u32)) -> Option<Pixels> {
    if !from.sound() || to.0 == 0 || to.1 == 0 {
        return None;
    }
    if (from.w, from.h) == to {
        return Some(from.clone());
    }
    // Where each line of the result falls between two of the picture's.
    let along = |n: u32, of: u32| -> Vec<(usize, usize, u32)> {
        (0..n)
            .map(|i| {
                let at = ((f64::from(i) + 0.5) * f64::from(of) / f64::from(n) - 0.5).clamp(0.0, f64::from(of - 1));
                let first = at as usize;
                (first, (first + 1).min(of as usize - 1), ((at - at.floor()) * 256.0) as u32)
            })
            .collect()
    };
    let (xs, ys) = (along(to.0, from.w), along(to.1, from.h));
    let row = from.w as usize * 4;
    let mut bgra = Vec::with_capacity(to.0 as usize * to.1 as usize * 4);
    for &(y0, y1, v) in &ys {
        let (top, low) = (&from.bgra[y0 * row..][..row], &from.bgra[y1 * row..][..row]);
        for &(x0, x1, u) in &xs {
            for c in 0..4 {
                let mix = |line: &[u8]| u32::from(line[x0 * 4 + c]) * (256 - u) + u32::from(line[x1 * 4 + c]) * u;
                bgra.push(((mix(top) * (256 - v) + mix(low) * v + 32768) >> 16) as u8);
            }
        }
    }
    Some(Pixels { w: to.0, h: to.1, bgra })
}

/// The size a design is prepared at for a screen: its own, or in proportion
/// where a side would be more than `most`.
pub fn size_for((w, h): (u32, u32), most: u32) -> (u32, u32) {
    let long = w.max(h).max(1);
    if long <= most {
        return (w.max(1), h.max(1));
    }
    let by = |n: u32| ((u64::from(n) * u64::from(most) / u64::from(long)) as u32).max(1);
    (by(w), by(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fills_the_screen_whatever_its_shape() {
        assert_eq!(filling((1920, 1080), (1920, 1080)), (1920, 1080));
        assert_eq!(filling((4000, 1000), (1920, 1080)), (4320, 1080));
        assert_eq!(filling((1000, 4000), (1920, 1080)), (1920, 7680));
        assert_eq!(filling((0, 0), (10, 10)), (10, 10));
        for (w, h) in [(333, 777), (1919, 1081), (3, 2)] {
            let f = filling((w, h), (2560, 1600));
            assert!(f.0 >= 2560 && f.1 >= 1600, "{f:?}");
        }
    }

    #[test]
    fn the_middle_is_kept() {
        let wide = Pixels { w: 4, h: 1, bgra: (0..16).collect() };
        assert_eq!(middle(&wide, (2, 1)).unwrap().bgra, (4..12).collect::<Vec<u8>>());
        let tall = Pixels { w: 1, h: 4, bgra: (0..16).collect() };
        assert_eq!(middle(&tall, (1, 2)).unwrap().bgra, (4..12).collect::<Vec<u8>>());
        let small = middle(&tall, (20, 20)).unwrap();
        assert_eq!((small.w, small.h, small.bgra), (1, 1, vec![4, 5, 6, 7]), "too small for the screen: its shape all the same");
        assert!(middle(&Pixels { w: 9, h: 9, bgra: vec![] }, (1, 1)).is_none());
    }

    #[test]
    fn stretching_keeps_the_edges_and_smooths_between() {
        let two = Pixels { w: 2, h: 1, bgra: vec![0, 0, 0, 0, 200, 200, 200, 200] };
        let four = stretched(&two, (4, 2)).unwrap();
        let line: Vec<u8> = four.bgra[..16].chunks(4).map(|p| p[0]).collect();
        assert_eq!((four.w, four.h, line), (4, 2, vec![0, 50, 150, 200]));
        assert_eq!(four.bgra[..16], four.bgra[16..]);
        assert_eq!(stretched(&two, (2, 1)), Some(two.clone()));
        assert_eq!(stretched(&two, (0, 1)), None);
    }

    #[test]
    fn a_very_large_screen_is_prepared_smaller_and_in_proportion() {
        assert_eq!(size_for((2880, 1800), 4096), (2880, 1800));
        assert_eq!(size_for((7680, 4320), 4096), (4096, 2304));
    }
}
