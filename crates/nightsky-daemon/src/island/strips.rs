//! Strips for review, written only when `NIGHTSKY_PREVIEW_DIR` is set: frames a
//! fixed time apart side by side, each with a bar under it as long as its time
//! of the strip's; amber while the thing moves, red on a frame it lands on (an
//! impact or a squash), green once it stands.

use std::path::{Path, PathBuf};

/// A frame every 8 ms.
pub const EVERY: u32 = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Moving,
    Landing,
    Still,
}

/// One frame: its BGRA pixels, its time and what it shows.
pub struct Frame {
    pub pixels: Vec<u8>,
    pub ms: f32,
    pub mark: Mark,
}

/// The folder to write to, made; none when no strips are asked for.
pub fn dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("NIGHTSKY_PREVIEW_DIR")?);
    std::fs::create_dir_all(&dir).unwrap();
    // SAFETY: COM for this test thread, for writing the pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    Some(dir)
}

/// The times of a strip from 0 to `last` ms, a frame every 8 ms.
pub fn times(last: u32) -> Vec<f32> {
    (0..=last / EVERY).map(|k| (k * EVERY) as f32).collect()
}

/// `w` x `h` pixels of `px` (a picture `pw` wide) from (`x`, `y`).
pub fn crop(px: &[u8], pw: u32, (x, y, w, h): (u32, u32, u32, u32)) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for row in y..y + h {
        let at = ((row * pw + x) * 4) as usize;
        out.extend_from_slice(&px[at..at + (w * 4) as usize]);
    }
    out
}

/// `px` (`w` x `h`) enlarged `k` times, each pixel a `k` x `k` block.
pub fn enlarge(px: &[u8], w: u32, h: u32, k: u32) -> Vec<u8> {
    let mut big = Vec::with_capacity((w * h * k * k * 4) as usize);
    for y in 0..h * k {
        for x in 0..w * k {
            let at = (((y / k) * w + x / k) * 4) as usize;
            big.extend_from_slice(&px[at..at + 4]);
        }
    }
    big
}

/// A backdrop for a window's see-through parts: a dark desktop, or a light one.
pub fn backdrop(light: bool) -> [u8; 3] {
    if light { [0xD2, 0xCA, 0xC6] } else { [0x30, 0x22, 0x1C] }
}

/// Writes `frames` (each `w` x `h` premultiplied pixels) as one sheet over
/// `back` (BGR), `cols` to a row, enlarged `k` times, to `dir/name`;
/// `last` is the strip's last time.
#[allow(clippy::too_many_arguments)]
pub fn save(dir: &Path, name: &str, frames: &[Frame], (w, h): (u32, u32), cols: u32, last: f32, k: u32, back: [u8; 3]) {
    let rows = (frames.len() as u32).div_ceil(cols);
    // Each cell: the frame, a gap, a 4 px bar and a gap.
    let (cw, ch) = (w + 3, h + 8);
    let (sw, sh) = (cw * cols, ch * rows);
    let mut sheet: Vec<u8> = [0x30, 0x30, 0x30, 0xFF].repeat((sw * sh) as usize);
    for (n, f) in frames.iter().enumerate() {
        let (x0, y0) = ((n as u32 % cols) * cw, (n as u32 / cols) * ch);
        for y in 0..h {
            let dst = (((y0 + y) * sw + x0) * 4) as usize;
            for x in 0..w as usize {
                let src = &f.pixels[(y * w * 4) as usize + x * 4..][..4];
                let a = u32::from(src[3]);
                for c in 0..3 {
                    sheet[dst + x * 4 + c] = (u32::from(src[c]) + u32::from(back[c]) * (255 - a) / 255).min(255) as u8;
                }
            }
        }
        let len = ((f.ms / last.max(1.0)) * w as f32).round().max(2.0) as u32;
        let colour = match f.mark {
            Mark::Moving => [0x40, 0xC0, 0xF0, 0xFF],
            Mark::Landing => [0x40, 0x40, 0xF0, 0xFF],
            Mark::Still => [0x50, 0xD0, 0x40, 0xFF],
        };
        for y in h + 2..h + 6 {
            for x in 0..len.min(w) {
                let at = (((y0 + y) * sw + x0 + x) * 4) as usize;
                sheet[at..at + 4].copy_from_slice(&colour);
            }
        }
    }
    nightsky_win::image::save_png(&dir.join(name), &enlarge(&sheet, sw, sh, k), sw * k, sh * k).unwrap();
}
