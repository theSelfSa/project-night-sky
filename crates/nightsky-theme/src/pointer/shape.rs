//! Knowing a pointer by its shape. Apps carry private pointers, and the numbers
//! those go by change with every build, so the only thing that holds still is
//! what they look like. A pointer is cut down to a small picture of where it
//! shows anything and where its dark ink is, whatever its size, and compared
//! with the shapes in [`table`]. The ink is what tells a magnifier with a plus
//! from one with a minus, which have the same outline. The match has to be
//! close: an app's or a game's own pointer that only looks a bit like one of
//! these stays exactly as it is.

use super::Role;

mod table;

/// Cells along each side of a signature.
pub const GRID: usize = 32;

/// How far off two pointers can be and still be the same shape, in cells. This
/// comes from measuring every pointer on a PC, some 4,000: every copy of a known
/// shape comes within it at every size, Windows' own arrows stay over 40 away,
/// and the closest other shape is at 14. A coarser grid than the one here lets
/// the four-way move pointers in.
const CLOSE: u32 = 12;

/// How much of a cell has to be covered for it to count.
const COVERED: f32 = 0.3;

/// A pointer's picture, one row after another from the top left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Silhouette {
    pub width: usize,
    pub height: usize,
    /// Where it shows anything.
    pub solid: Vec<bool>,
    /// Which of those are dark.
    pub dark: Vec<bool>,
}

/// One picture cut down to [`GRID`] rows of bits.
type Plane = [u32; GRID];

/// A shape reduced to the same size, whatever size it was drawn at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Signature {
    pub solid: Plane,
    pub dark: Plane,
}

impl Default for Signature {
    fn default() -> Self {
        Self { solid: [0; GRID], dark: [0; GRID] }
    }
}

/// The smallest box round what's set: left, top, width and height.
fn bounds(cells: &[bool], width: usize, height: usize) -> Option<(usize, usize, usize, usize)> {
    let (mut left, mut top, mut right, mut bottom) = (usize::MAX, usize::MAX, 0, 0);
    for y in 0..height {
        for x in 0..width {
            if cells[y * width + x] {
                (left, top, right, bottom) = (left.min(x), top.min(y), right.max(x), bottom.max(y));
            }
        }
    }
    (left != usize::MAX).then(|| (left, top, right - left + 1, bottom - top + 1))
}

/// The whole pixels that the stretch from `from` to `to` touches, each with how
/// much of it lies inside. Stretches past `limit` pixels have none there.
fn overlaps(from: f32, to: f32, limit: usize) -> impl Iterator<Item = (usize, f32)> {
    let first = from.max(0.0).floor() as usize;
    let last = (to.max(0.0).ceil() as usize).min(limit);
    (first..last).map(move |pixel| (pixel, (to.min(pixel as f32 + 1.0) - from.max(pixel as f32)).max(0.0)))
}

impl Silhouette {
    /// Fits the shape's own box to the grid, keeping its proportions, so that
    /// neither its size nor where it sits in its frame matters.
    pub fn signature(&self) -> Signature {
        let Some((left, top, wide, tall)) = bounds(&self.solid, self.width, self.height) else { return Signature::default() };
        let span = wide.max(tall);
        let cell = span as f32 / GRID as f32;
        let (pad_x, pad_y) = ((span - wide) as f32 / 2.0, (span - tall) as f32 / 2.0);
        let plane = |cells: &[bool]| {
            let mut rows = [0u32; GRID];
            for (gy, bits) in rows.iter_mut().enumerate() {
                let y0 = gy as f32 * cell - pad_y;
                for gx in 0..GRID {
                    let x0 = gx as f32 * cell - pad_x;
                    let mut covered = 0.0;
                    for (y, high) in overlaps(y0, y0 + cell, tall) {
                        for (x, wide_part) in overlaps(x0, x0 + cell, wide) {
                            if cells[(top + y) * self.width + left + x] {
                                covered += high * wide_part;
                            }
                        }
                    }
                    if covered >= COVERED * cell * cell {
                        *bits |= 1 << gx;
                    }
                }
            }
            rows
        };
        Signature { solid: plane(&self.solid), dark: plane(&self.dark) }
    }
}

/// The plane with every cell grown by one each way.
fn grown(plane: &Plane) -> Plane {
    let mut out = [0u32; GRID];
    for (y, row) in plane.iter().enumerate() {
        let wide = row | row << 1 | row >> 1;
        out[y] |= wide;
        if y > 0 {
            out[y - 1] |= wide;
        }
        if y + 1 < GRID {
            out[y + 1] |= wide;
        }
    }
    out
}

/// Cells of `a` nowhere near any of `b`, and the other way round. Stretching a
/// pointer to another size moves its edges by a cell here and there, which
/// isn't a difference of shape; a part that isn't there is.
fn apart(a: &Plane, b: &Plane) -> u32 {
    let (near_a, near_b) = (grown(a), grown(b));
    (0..GRID).map(|y| (a[y] & !near_b[y]).count_ones() + (b[y] & !near_a[y]).count_ones()).sum()
}

impl Signature {
    /// How far apart two shapes are.
    pub fn distance(&self, other: &Signature) -> u32 {
        apart(&self.solid, &other.solid) + apart(&self.dark, &other.dark)
    }
}

impl Signature {
    /// Cells that differ at all. It tells apart shapes that [`distance`] calls
    /// the same, such as the tiny plus and link marks on a drag pointer.
    ///
    /// [`distance`]: Signature::distance
    pub fn exact(&self, other: &Signature) -> u32 {
        (0..GRID).map(|y| (self.solid[y] ^ other.solid[y]).count_ones() + (self.dark[y] ^ other.dark[y]).count_ones()).sum()
    }
}

/// Every role a known shape stands for.
pub fn roles() -> Vec<Role> {
    let mut roles: Vec<Role> = Vec::new();
    for (role, ..) in table::SHAPES {
        if !roles.contains(role) {
            roles.push(*role);
        }
    }
    roles
}

/// The closest known shape and how far off it is, matching or not.
pub fn nearest(signature: &Signature) -> Option<(Role, u32)> {
    table::SHAPES.iter().map(|(role, solid, dark)| (*role, signature.distance(&Signature { solid: *solid, dark: *dark }))).min_by_key(|(_, far)| *far)
}

/// The role of this shape, or nothing for a shape that isn't known.
pub fn identify(signature: &Signature) -> Option<Role> {
    if signature.solid == [0; GRID] {
        return None;
    }
    table::SHAPES
        .iter()
        .map(|(role, solid, dark)| (*role, Signature { solid: *solid, dark: *dark }))
        .filter(|(_, known)| signature.distance(known) <= CLOSE)
        .min_by_key(|(_, known)| signature.exact(known))
        .map(|(role, _)| role)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pointer::sprite;
    use crate::{Mode, builtins, resolve};

    /// A picture made of `paint`, which is told each pixel's place in the unit
    /// square and answers whether it shows and whether it's dark.
    fn drawn(size: usize, paint: impl Fn(f32, f32) -> (bool, bool)) -> Silhouette {
        let mut out = Silhouette { width: size, height: size, solid: vec![false; size * size], dark: vec![false; size * size] };
        for y in 0..size {
            for x in 0..size {
                let (solid, dark) = paint((x as f32 + 0.5) / size as f32, (y as f32 + 0.5) / size as f32);
                out.solid[y * size + x] = solid;
                out.dark[y * size + x] = dark;
            }
        }
        out
    }

    fn inside(points: &[(f32, f32)], x: f32, y: f32) -> bool {
        let mut hit = false;
        for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
            if (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0) {
                hit = !hit;
            }
        }
        hit
    }

    /// The arrow every system has had, on the 32 grid.
    const ARROW: [(f32, f32); 7] = [(1.0, 1.0), (1.0, 18.0), (5.5, 14.0), (8.5, 21.0), (11.0, 20.0), (8.0, 13.5), (13.5, 13.5)];

    fn arrow(size: usize, ink: fn(f32, f32) -> bool) -> Silhouette {
        drawn(size, |x, y| {
            let shows = inside(&ARROW, x * 32.0, y * 32.0);
            (shows, shows && ink(x, y))
        })
    }

    /// A glass with a sign in it, and a handle.
    fn magnifier(size: usize, plus: bool) -> Silhouette {
        drawn(size, |x, y| {
            let (dx, dy) = (x - 0.4, y - 0.4);
            let round = dx * dx + dy * dy < 0.09;
            let handle = (x - y).abs() < 0.06 && x > 0.6 && x < 0.95;
            let sign = (dy.abs() < 0.04 && dx.abs() < 0.2) || (plus && dx.abs() < 0.04 && dy.abs() < 0.2);
            (round || handle, handle || (round && sign))
        })
    }

    #[test]
    fn nothing_showing_is_nothing_known() {
        assert_eq!(identify(&drawn(32, |_, _| (false, false)).signature()), None);
    }

    #[test]
    fn neither_size_nor_place_in_the_frame_changes_a_shape() {
        let shape = |size: usize, left: f32, top: f32| {
            drawn(size, move |x, y| {
                let (x, y) = (x - left, y - top);
                let shows = ((0.1875..0.3125).contains(&x) && (0.0..0.5).contains(&y)) || ((0.0..0.5).contains(&x) && (0.1875..0.3125).contains(&y));
                (shows, false)
            })
            .signature()
        };
        let first = shape(32, 0.0, 0.0);
        for (size, left, top) in [(32, 0.25, 0.125), (40, 0.125, 0.375), (48, 0.25, 0.25), (96, 0.5, 0.5)] {
            assert!(first.distance(&shape(size, left, top)) <= CLOSE, "{size}");
        }
    }

    #[test]
    fn a_small_shape_is_filled_in_when_it_grows_to_the_grid() {
        let out = drawn(32, |x, y| ((0.25..0.5).contains(&x) && (0.25..0.5).contains(&y), false)).signature();
        assert_eq!(out.solid, [u32::MAX; GRID]);
    }

    #[test]
    fn ink_tells_a_plus_from_a_minus_in_the_same_outline() {
        for size in [32, 40, 48] {
            let (plus, minus) = (magnifier(size, true), magnifier(size, false));
            assert_eq!(plus.solid, minus.solid);
            assert!(plus.signature().distance(&minus.signature()) > CLOSE, "{size}");
        }
    }

    #[test]
    fn a_stray_cell_or_two_is_no_difference_but_a_missing_part_is() {
        let mut bar = Signature::default();
        bar.solid[14..18].fill(u32::MAX);
        let mut nudged = bar;
        nudged.solid[18] |= 1 << 10;
        assert_eq!(bar.distance(&nudged), 0);
        assert_eq!(bar.exact(&nudged), 1);
        let mut cut = bar;
        cut.solid[14..18].fill(0x0000_FFFF);
        assert!(bar.distance(&cut) > CLOSE);
    }

    #[test]
    fn random_shapes_match_nothing() {
        let mut seed = 0x2545_F491u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32
        };
        for shape in 0..2000 {
            // A few blocks and bars thrown down, as a game's pointer might be.
            let blocks: Vec<(f32, f32, f32, f32, bool)> = (0..2 + shape % 6).map(|_| (next(), next(), next() * 0.5, next() * 0.5, next() > 0.5)).collect();
            let paint = |x: f32, y: f32| {
                let hit = blocks.iter().find(|(left, top, wide, tall, _)| x >= *left && y >= *top && x < left + wide && y < top + tall);
                (hit.is_some(), hit.is_some_and(|block| block.4))
            };
            for size in [32, 48] {
                let signature = drawn(size, paint).signature();
                assert_eq!(identify(&signature), None, "{blocks:?}");
            }
        }
    }

    #[test]
    fn a_plain_arrow_matches_nothing() {
        let inks: [fn(f32, f32) -> bool; 3] = [|_, _| false, |_, _| true, |x, y| x * 32.0 < 2.0 || y * 32.0 < 2.0];
        for size in [32, 40, 48, 64] {
            for ink in inks {
                let signature = arrow(size, ink).signature();
                assert_ne!(signature, Signature::default());
                assert_eq!(identify(&signature), None, "{size}");
            }
        }
    }

    /// Project Night Sky's own art isn't what apps show, but an arrow is an arrow.
    #[test]
    fn no_design_of_an_arrow_matches_anything() {
        for pack in builtins() {
            let theme = resolve(&pack.id, &[], Mode::Dark).0;
            for size in [32, 48] {
                let art = sprite(&theme, Role::Arrow, size, 0.0);
                let pixels: Vec<_> = art.chunks_exact(4).collect();
                let light = |p: &[u8]| p[0] as u32 * 3 + p[1] as u32 * 6 + p[2] as u32;
                let outline = Silhouette { width: size, height: size, solid: pixels.iter().map(|p| p[3] >= 128).collect(), dark: pixels.iter().map(|p| p[3] >= 128 && light(p) < 960).collect() };
                assert_eq!(identify(&outline.signature()), None, "{}", pack.id);
            }
        }
    }

    #[test]
    fn every_known_shape_is_itself_and_only_itself() {
        for (role, solid, dark) in table::SHAPES {
            let known = Signature { solid: *solid, dark: *dark };
            assert_eq!(identify(&known), Some(*role));
            let twin = table::SHAPES.iter().find(|(other, s, d)| other != role && s == solid && d == dark);
            assert!(twin.is_none(), "{:?} and {:?}", role, twin.map(|t| t.0));
        }
    }

    #[test]
    fn the_table_stands_for_a_set_of_painted_pointers() {
        let roles = roles();
        assert!(roles.iter().all(|role| Role::all().any(|painted| painted == *role)));
        for role in [Role::ColResize, Role::RowResize, Role::Grab, Role::Grabbing, Role::ZoomIn, Role::ZoomOut, Role::Copy, Role::Alias, Role::Cell, Role::VerticalText, Role::Pan, Role::DragMove, Role::DragCopy, Role::DragLink, Role::No] {
            assert!(roles.contains(&role), "{}", role.name());
        }
    }
}
