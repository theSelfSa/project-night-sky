//! The Dissolve: a closed window's picture breaks into specks that lift,
//! drift, shrink and fade, swept across it with a little noise, every one
//! gone exactly as the close's time ends.
//!
//! The graphics card works out each speck from its number, a seed and the
//! time (`fly.hlsl`'s `dust_vs`); this is the same sum on the processor, for
//! the checks. The two must stay alike.

/// When a speck at the far end of the sweep starts, as a share of the time.
pub const SWEEP: f32 = 0.55;
/// The most a speck's start is moved by its noise.
pub const NOISE: f32 = 0.13;
/// How long a speck takes to go, as a share of the time: the last one
/// starts by 0.68 and is gone before the end.
pub const LIFE: f32 = 0.3;

/// A number from 0 to 4294967295, spread evenly from any other.
pub fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

/// A share from 0 to just under 1, from a number.
pub fn share(x: u32) -> f32 {
    hash(x) as f32 * (1.0 / 4_294_967_296.0)
}

/// One speck at a moment: how far it has drifted (as a share of the drift),
/// how big it is (1 whole), and how much shows (1 all).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speck {
    pub gone: f32,
    pub size: f32,
    pub shows: f32,
}

/// Where the sweep has reached a speck at (`u`, `v`) of the picture (0 to
/// 1 each way), going `sweep` (a direction): 0 first, 1 last.
pub fn along(u: f32, v: f32, sweep: (f32, f32)) -> f32 {
    let reach = (sweep.0.abs() + sweep.1.abs()).max(1e-6) * 0.5;
    (((u - 0.5) * sweep.0 + (v - 0.5) * sweep.1) / reach * 0.5 + 0.5).clamp(0.0, 1.0)
}

/// Speck `i` of a picture `cols` by `rows` specks, `p` (0 to 1) of the way through.
pub fn speck(i: u32, cols: u32, rows: u32, seed: u32, sweep: (f32, f32), p: f32) -> Speck {
    let (x, y) = (i % cols.max(1), i / cols.max(1));
    let (u, v) = ((x as f32 + 0.5) / cols.max(1) as f32, (y as f32 + 0.5) / rows.max(1) as f32);
    let start = along(u, v, sweep) * SWEEP + share(i.wrapping_mul(3).wrapping_add(seed)) * NOISE;
    let q = ((p - start) / LIFE).clamp(0.0, 1.0);
    Speck { gone: q * q, size: 1.0 - q * 0.7, shows: 1.0 - q }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_speck_leaves_before_its_turn_and_all_are_gone_at_the_end() {
        let (cols, rows) = (96, 60);
        for sweep in [(1.0, 0.0), (-1.0, 0.0), (0.7, 0.7), (0.0, -1.0)] {
            for i in 0..cols * rows {
                let start = speck(i, cols, rows, 77, sweep, 0.0);
                assert_eq!(start, Speck { gone: 0.0, size: 1.0, shows: 1.0 }, "{i}: whole at the start");
                assert_eq!(speck(i, cols, rows, 77, sweep, 1.0).shows, 0.0, "{i}: gone at the end");
                // Before the sweep could reach it, it stays whole.
                let (x, y) = (i % cols, i / cols);
                let earliest = along((x as f32 + 0.5) / cols as f32, (y as f32 + 0.5) / rows as f32, sweep) * SWEEP;
                assert_eq!(speck(i, cols, rows, 77, sweep, earliest - 0.001).shows, 1.0);
            }
        }
    }

    #[test]
    fn the_sweep_crosses_the_picture_from_its_first_side() {
        let (cols, rows) = (100, 10);
        let gone = |p: f32, from: u32, to: u32| (from..to).flat_map(|x| (0..rows).map(move |y| y * cols + x)).map(|i| speck(i, cols, rows, 5, (1.0, 0.0), p).shows).sum::<f32>();
        // A third of the way through, the left side is going and the right still whole.
        let (left, right) = (gone(0.33, 0, 20), gone(0.33, 80, 100));
        assert!(left < right, "{left} {right}");
        assert_eq!(right, 200.0);
    }

    #[test]
    fn the_noise_is_spread_and_the_same_every_time() {
        let shares: Vec<f32> = (0..1000).map(share).collect();
        let mean = shares.iter().sum::<f32>() / 1000.0;
        assert!((mean - 0.5).abs() < 0.05, "{mean}");
        assert!(shares.iter().all(|s| (0.0..1.0).contains(s)));
        assert_eq!(hash(12345), hash(12345));
        assert_ne!(hash(1), hash(2));
    }
}
