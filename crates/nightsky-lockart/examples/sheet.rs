//! Puts PNGs on one sheet, made smaller: `sheet out.png <columns> <cell width> a.png b.png …`
//! `a.png-b.png` shows how two pictures of one size differ, three times as strong.
//! `a.png@x,y,w,h` shows only that part.

struct Rgb {
    w: usize,
    h: usize,
    p: Vec<u8>,
}

fn load(name: &str) -> Rgb {
    let (path, part) = name.split_once('@').map_or((name, None), |(p, c)| (p, Some(c)));
    let mut d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap_or_else(|_| panic!("no {path}"))));
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().expect("not a PNG");
    let mut buf = vec![0; r.output_buffer_size().expect("too large")];
    let i = r.next_frame(&mut buf).expect("a broken PNG");
    let n = i.color_type.samples();
    let (w, h) = (i.width as usize, i.height as usize);
    let whole = Rgb { w, h, p: buf[..i.buffer_size()].chunks_exact(n).flat_map(|c| if n < 3 { [c[0]; 3] } else { [c[0], c[1], c[2]] }).collect() };
    let Some(part) = part else { return whole };
    let c: Vec<usize> = part.split(',').map(|v| v.parse().expect("x,y,w,h")).collect();
    let (cw, ch) = (c[2].min(w - c[0]), c[3].min(h - c[1]));
    let p = (0..ch).flat_map(|y| whole.p[((c[1] + y) * w + c[0]) * 3..][..cw * 3].to_vec()).collect();
    Rgb { w: cw, h: ch, p }
}

fn smaller(s: &Rgb, w: usize) -> Rgb {
    let w = w.min(s.w * 4);
    let h = (s.h * w).div_ceil(s.w);
    let mut p = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        let (y0, y1) = (y * s.h / h, ((y + 1) * s.h / h).max(y * s.h / h + 1).min(s.h));
        for x in 0..w {
            let (x0, x1) = (x * s.w / w, ((x + 1) * s.w / w).max(x * s.w / w + 1).min(s.w));
            for c in 0..3 {
                let sum: usize = (y0..y1).flat_map(|y| (x0..x1).map(move |x| (y * s.w + x) * 3 + c)).map(|i| s.p[i] as usize).sum();
                p.push((sum / ((y1 - y0) * (x1 - x0)).max(1)) as u8);
            }
        }
    }
    Rgb { w, h, p }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, cols, cell, files @ ..] = &args[..] else { panic!("sheet <out.png> <columns> <cell width> <pictures…>") };
    let (cols, cell): (usize, usize) = (cols.parse().expect("columns"), cell.parse().expect("a width"));
    let cells: Vec<Rgb> = files
        .iter()
        .map(|f| {
            let whole = match f.split_once(".png-") {
                Some((a, b)) => {
                    let (a, b) = (load(&format!("{a}.png")), load(b));
                    assert_eq!((a.w, a.h), (b.w, b.h), "not one size: {f}");
                    let off: Vec<u8> = a.p.iter().zip(&b.p).map(|(a, b)| a.abs_diff(*b)).collect();
                    println!("{f}: {:.2} of 255 apart on average", off.iter().map(|v| *v as f64).sum::<f64>() / off.len() as f64);
                    Rgb { p: off.iter().map(|v| v.saturating_mul(3)).collect(), ..a }
                }
                None => load(f),
            };
            smaller(&whole, cell)
        })
        .collect();
    let gap = 8;
    let rows: Vec<usize> = cells.chunks(cols).map(|r| r.iter().map(|c| c.h).max().unwrap_or(0)).collect();
    let (w, h) = (cols * (cell + gap) + gap, rows.iter().map(|h| h + gap).sum::<usize>() + gap);
    let mut p = vec![90u8; w * h * 3];
    let mut top = gap;
    for (r, row) in cells.chunks(cols).enumerate() {
        for (i, c) in row.iter().enumerate() {
            for y in 0..c.h {
                let at = ((top + y) * w + gap + i * (cell + gap)) * 3;
                p[at..at + c.w * 3].copy_from_slice(&c.p[y * c.w * 3..][..c.w * 3]);
            }
        }
        top += rows[r] + gap;
    }
    let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(out).expect("can't write there")), w as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().and_then(|mut w| w.write_image_data(&p)).expect("can't write the picture");
}
