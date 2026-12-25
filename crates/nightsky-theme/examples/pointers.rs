//! Design check: `cargo run -p nightsky-theme --example pointers -- <folder> [size]`
//! writes one sheet for every theme and mode, each pointer over white, grey and black.

use nightsky_theme::pointer::{Role, png, sprite};
use nightsky_theme::{Mode, builtins, resolve};

/// Pointers to a line of the sheet.
const WIDE: usize = 17;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = std::path::PathBuf::from(&args[1]);
    let size: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(64);
    std::fs::create_dir_all(&dir).unwrap();
    let bands = [0xFFu8, 0x80, 0x00];
    let cell = size + 8;
    for pack in builtins() {
        for mode in [Mode::Dark, Mode::Light] {
            if mode == Mode::Light && !pack.modes.contains(&Mode::Light) {
                continue;
            }
            let theme = resolve(&pack.id, &[], mode).0;
            let roles: Vec<Role> = Role::all().collect();
            let lines = roles.len().div_ceil(WIDE);
            let (w, h) = (cell * WIDE, cell * bands.len() * lines);
            let mut sheet = vec![0u8; w * h * 4];
            for line in 0..lines {
                for (band, grey) in bands.iter().enumerate() {
                    let row = line * bands.len() + band;
                    for px in sheet[row * cell * w * 4..(row + 1) * cell * w * 4].chunks_exact_mut(4) {
                        px.copy_from_slice(&[*grey, *grey, *grey, 255]);
                    }
                    for (col, role) in roles[line * WIDE..].iter().take(WIDE).enumerate() {
                        let t = if role.animated() { 0.3 } else { 0.0 };
                        let art = sprite(&theme, *role, size, t);
                        for y in 0..size {
                            for x in 0..size {
                                let s = &art[(y * size + x) * 4..][..4];
                                let at = ((row * cell + 4 + y) * w + col * cell + 4 + x) * 4;
                                let a = s[3] as u32;
                                for c in 0..3 {
                                    sheet[at + c] = ((s[c] as u32 * a + sheet[at + c] as u32 * (255 - a)) / 255) as u8;
                                }
                            }
                        }
                    }
                }
            }
            let name = format!("{}-{}.png", pack.id, if mode == Mode::Light { "light" } else { "dark" });
            std::fs::write(dir.join(name), png(&sheet, w, h)).unwrap();
        }
    }
}
