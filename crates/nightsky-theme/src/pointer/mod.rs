//! Mouse pointers in a theme's colours: eight designs, each painted fresh at
//! every size, and written as the `.cur` and `.ani` files Windows loads.

mod canvas;
mod file;
mod looks;
pub mod shape;

pub use file::png;

use std::io;
use std::path::{Path, PathBuf};

use crate::catalog::Theme;
use canvas::Canvas;

/// Every size a pointer is painted at, so that none is ever stretched: each of
/// the 15 pointer sizes in Settings, which go up in steps of 16, at 100%, 150%,
/// 200% and 300% display scale. 125% has no size of its own: Windows stays on 32.
pub const SIZES: [usize; 19] = [32, 48, 64, 72, 80, 96, 112, 120, 128, 144, 160, 168, 176, 192, 208, 216, 224, 240, 256];

/// The sizes of a busy animation. Windows' own stop at 64; these go on to 128,
/// which covers 400% display scale. Painting 18 frames at the largest sizes
/// would make every change of theme wait for pictures that hardly anyone sees.
const MOVING_SIZES: [usize; 7] = [32, 48, 64, 72, 80, 96, 128];

/// Frames round a busy animation, which are shown 20 times a second.
const FRAMES: usize = 18;
const JIFFIES: u32 = 3;

/// How many threads a set is painted on: enough that it's there in a moment,
/// few enough that nothing else notices.
const PAINTERS: usize = 3;

/// Goes up when what a design paints changes, so that older files aren't used.
const DESIGNS: u32 = 3;

/// Every pointer a theme paints: the ones Windows lets you set, then the ones
/// apps carry in their own files, which have no number at Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Arrow,
    Help,
    /// Working in the background: the arrow still clicks.
    Working,
    Busy,
    Cross,
    Text,
    Pen,
    No,
    SizeNs,
    SizeWe,
    SizeNwse,
    SizeNesw,
    Move,
    Up,
    Link,
    Pin,
    Person,
    /// Dragging a panel divider sideways: two upright bars with arrows.
    ColResize,
    RowResize,
    /// An open hand, ready to take hold.
    Grab,
    /// A closed hand, holding on.
    Grabbing,
    ZoomIn,
    ZoomOut,
    Copy,
    Alias,
    /// A thick plus, for picking a cell in a table.
    Cell,
    /// A text bar on its side.
    VerticalText,
    /// Scrolling by dragging or from the middle button, in any direction.
    Pan,
    DragMove,
    DragCopy,
    DragLink,
}

impl Role {
    /// The pointers Windows lets you set.
    pub const SYSTEM: [Role; 17] = [
        Role::Arrow,
        Role::Help,
        Role::Working,
        Role::Busy,
        Role::Cross,
        Role::Text,
        Role::Pen,
        Role::No,
        Role::SizeNs,
        Role::SizeWe,
        Role::SizeNwse,
        Role::SizeNesw,
        Role::Move,
        Role::Up,
        Role::Link,
        Role::Pin,
        Role::Person,
    ];

    /// The pointers only apps ask for.
    pub const PRIVATE: [Role; 14] = [
        Role::ColResize,
        Role::RowResize,
        Role::Grab,
        Role::Grabbing,
        Role::ZoomIn,
        Role::ZoomOut,
        Role::Copy,
        Role::Alias,
        Role::Cell,
        Role::VerticalText,
        Role::Pan,
        Role::DragMove,
        Role::DragCopy,
        Role::DragLink,
    ];

    /// Everything in a set.
    pub fn all() -> impl Iterator<Item = Role> {
        Role::SYSTEM.into_iter().chain(Role::PRIVATE)
    }

    /// The number Windows knows this pointer by, if it knows it at all.
    pub fn system_id(self) -> Option<u32> {
        Some(match self {
            Role::Arrow => 32512,
            Role::Text => 32513,
            Role::Busy => 32514,
            Role::Cross => 32515,
            Role::Up => 32516,
            Role::Pen => 32631,
            Role::SizeNwse => 32642,
            Role::SizeNesw => 32643,
            Role::SizeWe => 32644,
            Role::SizeNs => 32645,
            Role::Move => 32646,
            Role::No => 32648,
            Role::Link => 32649,
            Role::Working => 32650,
            Role::Help => 32651,
            Role::Pin => 32671,
            Role::Person => 32672,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Role::Arrow => "arrow",
            Role::Help => "help",
            Role::Working => "working",
            Role::Busy => "busy",
            Role::Cross => "cross",
            Role::Text => "text",
            Role::Pen => "pen",
            Role::No => "no",
            Role::SizeNs => "size-ns",
            Role::SizeWe => "size-we",
            Role::SizeNwse => "size-nwse",
            Role::SizeNesw => "size-nesw",
            Role::Move => "move",
            Role::Up => "up",
            Role::Link => "link",
            Role::Pin => "pin",
            Role::Person => "person",
            Role::ColResize => "col-resize",
            Role::RowResize => "row-resize",
            Role::Grab => "grab",
            Role::Grabbing => "grabbing",
            Role::ZoomIn => "zoom-in",
            Role::ZoomOut => "zoom-out",
            Role::Copy => "copy",
            Role::Alias => "alias",
            Role::Cell => "cell",
            Role::VerticalText => "vertical-text",
            Role::Pan => "pan",
            Role::DragMove => "drag-move",
            Role::DragCopy => "drag-copy",
            Role::DragLink => "drag-link",
        }
    }

    pub fn animated(self) -> bool {
        matches!(self, Role::Busy | Role::Working)
    }

    /// Its file in a set.
    pub fn file(self) -> String {
        format!("{}.{}", self.name(), if self.animated() { "ani" } else { "cur" })
    }

    /// Where it clicks, on the 32 grid.
    fn hot(self) -> (f32, f32) {
        match self {
            Role::Arrow | Role::Working | Role::Help | Role::Pin | Role::Person | Role::Pen | Role::Copy | Role::Alias | Role::DragMove | Role::DragCopy | Role::DragLink => (2.0, 2.0),
            Role::Link => (11.0, 2.0),
            Role::Up => (16.0, 3.0),
            Role::ZoomIn | Role::ZoomOut => (13.0, 13.0),
            _ => (16.0, 16.0),
        }
    }
}

/// `role` at `size` pixels, loop position `t`: straight RGBA, top row first.
pub fn sprite(theme: &Theme, role: Role, size: usize, t: f32) -> Vec<u8> {
    let mut canvas = Canvas::new(size);
    looks::paint(theme.pointer, role, &mut canvas, theme, t);
    canvas.pixels()
}

/// What Windows loads for `role`.
fn picture(theme: &Theme, role: Role) -> Vec<u8> {
    if role.animated() {
        let frame = |n: usize| file::cursor(&MOVING_SIZES.map(|size| (size, sprite(theme, role, size, n as f32 / FRAMES as f32))), role.hot());
        file::animation(&(0..FRAMES).map(frame).collect::<Vec<_>>(), JIFFIES)
    } else {
        file::cursor(&SIZES.map(|size| (size, sprite(theme, role, size, 0.0))), role.hot())
    }
}

/// Names a set by everything that shows in it, so that the same pointers are
/// only ever painted once.
pub fn key(theme: &Theme) -> String {
    let colours = [
        theme.ink, theme.soft, theme.signal, theme.accent, theme.hazard, theme.outline, theme.panel, theme.screen, theme.plate_lit, theme.plate_shade,
        theme.hot_lit, theme.hot_line, theme.tone_a, theme.tone_b, theme.tone_c,
    ];
    let mut hash = 0xCBF2_9CE4_8422_2325u64 ^ DESIGNS as u64;
    for byte in colours.iter().flat_map(|c| c.to_le_bytes()).chain([theme.pointer as u8]) {
        hash = (hash ^ byte as u64).wrapping_mul(0x0000_0100_0000_01B3);
    }
    format!("{hash:016x}")
}

/// The folder under `root` holding `theme`'s pointers, painted if they aren't
/// there yet. A set appears whole or not at all, and only the last few stay.
/// It's painted on a few threads, each of which does `begin` first.
pub fn set(theme: &Theme, root: &Path, begin: impl Fn() + Sync) -> io::Result<PathBuf> {
    let dir = root.join(key(theme));
    if dir.is_dir() {
        return Ok(dir);
    }
    let draft = root.join(format!("{}.draft", key(theme)));
    let _ = std::fs::remove_dir_all(&draft);
    std::fs::create_dir_all(&draft)?;
    let roles: Vec<Role> = Role::all().collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let some = || {
        begin();
        let mut painted = Vec::new();
        while let Some(&role) = roles.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            painted.push((role, picture(theme, role)));
        }
        painted
    };
    let painted: Vec<(Role, Vec<u8>)> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..PAINTERS).filter_map(|_| std::thread::Builder::new().spawn_scoped(scope, some).ok()).collect();
        jobs.into_iter().filter_map(|job| job.join().ok()).flatten().collect()
    });
    if painted.len() != Role::all().count() {
        return Err(io::Error::other("a pointer couldn't be painted"));
    }
    for (role, bytes) in painted {
        std::fs::write(draft.join(role.file()), bytes)?;
    }
    std::fs::rename(&draft, &dir)?;
    prune(root, &dir);
    Ok(dir)
}

/// Keeps the newest sets, and always `keep`.
fn prune(root: &Path, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    let mut sets: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .filter(|(_, path)| path.is_dir() && path != keep)
        .collect();
    sets.sort_by_key(|(when, _)| std::cmp::Reverse(*when));
    for (_, old) in sets.into_iter().skip(5) {
        let _ = std::fs::remove_dir_all(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mode, builtins, contrast, resolve};

    fn every_theme() -> Vec<Theme> {
        let mut out = Vec::new();
        for pack in builtins() {
            for mode in &pack.modes {
                out.push(resolve(&pack.id, &[], *mode).0);
            }
        }
        out
    }

    #[test]
    fn the_first_eight_themes_each_have_a_design_of_their_own() {
        // Eight designs for the eight themes they were drawn for. Themes added
        // since share them, and differ in their signature and colours instead.
        let mut styles: Vec<_> = builtins().iter().take(8).map(|p| resolve(&p.id, &[], Mode::Dark).0.pointer as u8).collect();
        styles.sort();
        styles.dedup();
        assert_eq!(styles.len(), 8);
    }

    #[test]
    fn crystal_is_graphite() {
        assert_eq!(resolve("crystal", &[], Mode::Dark).0.pointer, resolve("graphite", &[], Mode::Dark).0.pointer);
    }

    #[test]
    fn modes_of_a_theme_differ() {
        for id in ["washi", "bridge", "mobile-suit"] {
            assert_ne!(key(&resolve(id, &[], Mode::Dark).0), key(&resolve(id, &[], Mode::Light).0), "{id}");
        }
    }

    #[test]
    fn windows_numbers_are_all_different() {
        let mut ids: Vec<_> = Role::SYSTEM.iter().map(|role| role.system_id().unwrap()).collect();
        ids.sort();
        assert!(ids.windows(2).all(|w| w[0] != w[1]));
    }

    #[test]
    fn only_the_pointers_windows_shares_have_its_numbers() {
        assert!(Role::PRIVATE.iter().all(|role| role.system_id().is_none()));
        let mut names: Vec<_> = Role::all().map(Role::name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), Role::SYSTEM.len() + Role::PRIVATE.len());
    }

    /// Pixels that stand out on a background of this colour.
    fn standing_out(rgba: &[u8], ground: u32) -> usize {
        rgba.chunks_exact(4)
            .filter(|p| {
                let a = p[3] as f32 / 255.0;
                let mixed = |c: u8, g: u32| (c as f32 * a + g as f32 * (1.0 - a)) as u32;
                let colour = mixed(p[0], ground >> 16 & 255) << 16 | mixed(p[1], ground >> 8 & 255) << 8 | mixed(p[2], ground & 255);
                contrast(colour, ground) >= 3.0
            })
            .count()
    }

    #[test]
    fn every_pointer_shows_on_white_and_on_black() {
        for theme in every_theme() {
            for role in Role::all() {
                let art = sprite(&theme, role, 32, 0.0);
                for ground in [0xFFFFFF, 0x000000] {
                    let seen = standing_out(&art, ground);
                    assert!(seen >= 24, "{} {} shows only {seen} pixels on {ground:06x}", theme.id, role.name());
                }
            }
        }
    }

    #[test]
    fn nothing_is_cut_off_at_the_edge_of_its_frame() {
        for theme in every_theme() {
            for role in Role::all() {
                let art = sprite(&theme, role, 64, 0.3);
                let solid = |x: usize, y: usize| art[(y * 64 + x) * 4 + 3] > 200;
                let touching = (0..64).filter(|&n| solid(63, n) || solid(n, 63)).count();
                assert_eq!(touching, 0, "{} {} reaches the frame's edge", theme.id, role.name());
            }
        }
    }

    #[test]
    fn a_click_lands_on_the_pointer() {
        for theme in every_theme() {
            for role in [Role::Arrow, Role::Link, Role::Up].into_iter().chain(Role::PRIVATE) {
                let size = 64;
                let art = sprite(&theme, role, size, 0.0);
                let (x, y) = role.hot();
                let (x, y) = ((x * 2.0) as usize, (y * 2.0) as usize);
                // Within a pixel or two of the tip, as the rim makes it.
                let near = (x.saturating_sub(2)..x + 3).any(|px| (y.saturating_sub(2)..y + 3).any(|py| art[(py * size + px) * 4 + 3] > 200));
                assert!(near, "{} {}", theme.id, role.name());
            }
        }
    }

    #[test]
    fn every_size_settings_can_ask_for_is_painted() {
        for step in 0..15 {
            for scale in [1.0, 1.5, 2.0, 3.0] {
                let size = ((32 + step * 16) as f32 * scale) as usize;
                assert!(size > 256 || SIZES.contains(&size), "{size}");
            }
        }
        assert!(SIZES.windows(2).all(|p| p[0] < p[1]));
    }

    #[test]
    fn a_cursor_file_holds_every_size_with_its_click_point() {
        let theme = resolve("graphite", &[], Mode::Dark).0;
        let frames: Vec<_> = [32usize, 64, 128, 256].iter().map(|&s| (s, sprite(&theme, Role::Link, s, 0.0))).collect();
        let bytes = file::cursor(&frames, Role::Link.hot());
        let word = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let long = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize;
        assert_eq!((word(0), word(2), word(4)), (0, 2, 4));
        for (n, size) in [32usize, 64, 128, 256].iter().enumerate() {
            let entry = 6 + 16 * n;
            assert_eq!(bytes[entry] as usize, size % 256);
            assert_eq!((word(entry + 4) as usize, word(entry + 6) as usize), (size * 11 / 32, size / 16));
            let at = long(entry + 12);
            assert!(at + long(entry + 8) <= bytes.len());
            if *size >= file::PNG_FROM {
                assert_eq!(&bytes[at + 1..at + 4], b"PNG");
            } else {
                assert_eq!(long(at), 40);
            }
        }
    }

    #[test]
    fn animations_stay_small_enough_for_windows_to_load() {
        // The busiest designs are the ones that compress worst.
        for id in ["washi", "arc", "neo-tokyo"] {
            let theme = resolve(id, &[], Mode::Light).0;
            let bytes = picture(&theme, Role::Busy).len();
            assert!(bytes < 1 << 20, "{id} is {bytes} bytes");
        }
    }

    #[test]
    fn an_animation_holds_its_frames_in_order() {
        let frames = vec![vec![1u8, 2, 3], vec![4u8, 5, 6, 7]];
        let bytes = file::animation(&frames, 3);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize, bytes.len() - 8);
        assert_eq!(&bytes[8..16], b"ACONanih");
        assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 36);
        assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 2);
        assert_eq!(&bytes[56..60], b"LIST");
        assert_eq!(&bytes[64..68], b"fram");
    }

    #[test]
    fn a_set_is_painted_once_and_old_ones_go() {
        let root = std::env::temp_dir().join(format!("nightsky-pointers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let theme = resolve("section", &[], Mode::Dark).0;
        let dir = set(&theme, &root, || ()).unwrap();
        for role in Role::all() {
            assert!(dir.join(role.file()).is_file(), "{}", role.name());
        }
        let stamp = std::fs::metadata(dir.join("arrow.cur")).unwrap().modified().unwrap();
        assert_eq!(set(&theme, &root, || ()).unwrap(), dir);
        assert_eq!(std::fs::metadata(dir.join("arrow.cur")).unwrap().modified().unwrap(), stamp);
        for n in 0..8 {
            std::fs::create_dir_all(root.join(format!("old{n}"))).unwrap();
        }
        prune(&root, &dir);
        assert!(std::fs::read_dir(&root).unwrap().count() <= 6);
        assert!(dir.is_dir());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
