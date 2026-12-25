//! Pictures to files: `.cur` and `.ani`, as Windows reads them.

/// From this size up a frame is stored as PNG, below it as the plain bitmap
/// Windows' own pointers use. Windows refuses an `.ani` that gets too big, with
/// no error to say why (1.27 MB loaded, 1.74 MB didn't), so most of it has to be
/// compressed.
pub const PNG_FROM: usize = 48;

/// One frame's bytes: colour, then the mask that says what's see-through.
fn bitmap(rgba: &[u8], size: usize) -> Vec<u8> {
    let row = size.div_ceil(32) * 4;
    let image = size * size * 4;
    let mut out = Vec::with_capacity(40 + image + row * size);
    out.extend(40u32.to_le_bytes());
    out.extend((size as i32).to_le_bytes());
    // Twice the height: colour and mask are counted together.
    out.extend((size as i32 * 2).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend((image as u32).to_le_bytes());
    out.extend([0u8; 16]);
    for y in (0..size).rev() {
        for px in rgba[y * size * 4..(y + 1) * size * 4].chunks_exact(4) {
            out.extend([px[2], px[1], px[0], px[3]]);
        }
    }
    let mut mask = vec![0u8; row * size];
    for y in 0..size {
        for x in 0..size {
            if rgba[(y * size + x) * 4 + 3] == 0 {
                mask[(size - 1 - y) * row + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    out.extend(mask);
    out
}

/// A `.cur` holding every size in `frames`, each with its click point scaled from the 32 grid.
pub fn cursor(frames: &[(usize, Vec<u8>)], hot: (f32, f32)) -> Vec<u8> {
    let images: Vec<Vec<u8>> = frames
        .iter()
        .map(|(size, rgba)| if *size >= PNG_FROM { png(rgba, *size, *size) } else { bitmap(rgba, *size) })
        .collect();
    let mut out = Vec::new();
    out.extend(0u16.to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend((frames.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * frames.len();
    for ((size, _), image) in frames.iter().zip(&images) {
        let scale = *size as f32 / 32.0;
        let dimension = if *size >= 256 { 0 } else { *size as u8 };
        out.extend([dimension, dimension, 0, 0]);
        out.extend(((hot.0 * scale).round() as u16).to_le_bytes());
        out.extend(((hot.1 * scale).round() as u16).to_le_bytes());
        out.extend((image.len() as u32).to_le_bytes());
        out.extend((offset as u32).to_le_bytes());
        offset += image.len();
    }
    for image in images {
        out.extend(image);
    }
    out
}

fn riff(out: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(id);
    out.extend((data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}

/// An `.ani` of `.cur` frames, each held for `jiffies` sixtieths of a second.
pub fn animation(frames: &[Vec<u8>], jiffies: u32) -> Vec<u8> {
    let mut header = Vec::with_capacity(36);
    for field in [36, frames.len() as u32, frames.len() as u32, 0, 0, 32, 1, jiffies, 1] {
        header.extend(field.to_le_bytes());
    }
    let mut list = b"fram".to_vec();
    for frame in frames {
        riff(&mut list, b"icon", frame);
    }
    let mut body = b"ACON".to_vec();
    riff(&mut body, b"anih", &header);
    riff(&mut body, b"LIST", &list);
    let mut out = Vec::with_capacity(body.len() + 8);
    riff(&mut out, b"RIFF", &body);
    out
}

/// A PNG of straight RGBA pixels.
pub fn png(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width * 4 + 1) * height);
    for row in rgba.chunks_exact(width * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut head = Vec::with_capacity(13);
    head.extend((width as u32).to_be_bytes());
    head.extend((height as u32).to_be_bytes());
    head.extend([8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &head);
    chunk(&mut out, b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 4));
    chunk(&mut out, b"IEND", &[]);
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend(crc.to_be_bytes());
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for b in bytes {
        crc ^= *b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}
