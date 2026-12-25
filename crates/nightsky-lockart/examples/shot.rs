//! Draws a design to a PNG.
//!
//! `cargo run -p nightsky-lockart --example shot -- dial out.png [options]`
//!
//! `all` draws every design, `out.png` becoming `out-dial.png` and so on.
//! --size 2560x1600   --time 22:24:10   --date 2026-12-22   --24
//! --at rest|still|0.35 (seconds into the opening)|shown=0.4|in=0.3 (seconds
//! into the way in, over a made-up desktop)
//! --clock 3.5 (seconds since it was shown)   --nudge 0.5,-0.2   --hint
//! --bare (no weather, song, meeting or battery)   --long (long names)
//! --back wall.png   --front cutout.png   --calm
//! --ground wallpaper|clear (a clear one is laid over --back, or over white)

use nightsky_lockart::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::Result;

fn weekday(y: i32, m: i32, d: i32) -> u8 {
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    ((y + y / 4 - y / 100 + y / 400 + t[(m - 1) as usize] + d) % 7) as u8
}

fn load(path: &str) -> Pixels {
    let mut d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).expect("no such picture")));
    d.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = d.read_info().expect("not a PNG");
    let mut buf = vec![0; r.output_buffer_size().expect("too large")];
    let i = r.next_frame(&mut buf).expect("a broken PNG");
    let step = i.color_type.samples();
    let mut bgra = Vec::with_capacity((i.width * i.height * 4) as usize);
    for p in buf[..i.buffer_size()].chunks_exact(step) {
        let (r, g, b, a) = if step == 4 { (p[0], p[1], p[2], p[3]) } else { (p[0], p[0], p[0], p[1]) };
        let k = |c: u8| (c as u32 * a as u32 / 255) as u8;
        bgra.extend([k(b), k(g), k(r), a]);
    }
    Pixels { w: i.width, h: i.height, bgra }
}

fn save(path: &str, p: &Pixels) {
    let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path).expect("can't write there")), p.w, p.h);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    let rgb: Vec<u8> = p.bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    e.write_header().and_then(|mut w| w.write_image_data(&rgb)).expect("can't write the picture");
}

fn draw(gpu: &nightsky_paint::Gpu, design: Design, px: (u32, u32), layers: &Layers, facts: &Facts, at: &Moment) -> Result<Pixels> {
    let dc = gpu.context()?;
    let mut scene = Scene::new(&dc, design, px, layers)?;
    let props = |o| D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, bitmapOptions: o, ..Default::default() };
    let size = D2D_SIZE_U { width: px.0, height: px.1 };
    // SAFETY: our own device, pictures and mapping.
    unsafe {
        let target = dc.CreateBitmap(size, None, 0, &props(D2D1_BITMAP_OPTIONS_TARGET))?;
        dc.SetTarget(&target);
        dc.BeginDraw();
        dc.Clear(None);
        let next = scene.draw(&dc, facts, at);
        dc.EndDraw(None, None)?;
        let mut target = target;
        if layers.ground == Ground::Clear {
            // As two windows lie on one another.
            let under = dc.CreateBitmap(size, None, 0, &props(D2D1_BITMAP_OPTIONS_TARGET))?;
            dc.SetTarget(&under);
            dc.BeginDraw();
            dc.Clear(Some(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }));
            if let Some(b) = &layers.back {
                let wall = dc.CreateBitmap(D2D_SIZE_U { width: b.w, height: b.h }, Some(b.bgra.as_ptr().cast()), b.w * 4, &props(D2D1_BITMAP_OPTIONS_NONE))?;
                let k = (px.0 as f32 / b.w as f32).max(px.1 as f32 / b.h as f32);
                let (w, h) = (b.w as f32 * k, b.h as f32 * k);
                let (x, y) = ((px.0 as f32 - w) * 0.5, (px.1 as f32 - h) * 0.5);
                dc.DrawBitmap(&wall, Some(&D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
            }
            dc.DrawBitmap(&target, None, 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None);
            dc.EndDraw(None, None)?;
            target = under;
        }
        println!("{}: {:?}, opening {:.2} s, showing {:.2} s", design.id(), next?, scene.opening_seconds(at.still), scene.showing_seconds(at.still));
        let copy = dc.CreateBitmap(size, None, 0, &props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW))?;
        copy.CopyFromBitmap(None, &target, None)?;
        let map = copy.Map(D2D1_MAP_OPTIONS_READ)?;
        let mut bgra = Vec::new();
        for y in 0..px.1 {
            bgra.extend_from_slice(std::slice::from_raw_parts(map.bits.add((y * map.pitch) as usize), (px.0 * 4) as usize));
        }
        copy.Unmap()?;
        Ok(Pixels { w: px.0, h: px.1, bgra })
    }
}

/// The way in, over a sky with two windows on it.
fn way_in(gpu: &nightsky_paint::Gpu, design: Design, px: (u32, u32), layers: &Layers, t: f32, calm: bool) -> Result<Pixels> {
    let dc = gpu.context()?;
    let way = Reveal::new(&dc, design, px, layers)?;
    let props = |o| D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, bitmapOptions: o, ..Default::default() };
    let size = D2D_SIZE_U { width: px.0, height: px.1 };
    let (w, h) = (px.0 as f32, px.1 as f32);
    // SAFETY: our own device, pictures and mapping.
    unsafe {
        let over = dc.CreateBitmap(size, None, 0, &props(D2D1_BITMAP_OPTIONS_TARGET))?;
        dc.SetTarget(&over);
        dc.BeginDraw();
        dc.Clear(None);
        way.draw(&dc, t, calm);
        dc.EndDraw(None, None)?;
        let desk = dc.CreateBitmap(size, None, 0, &props(D2D1_BITMAP_OPTIONS_TARGET))?;
        dc.SetTarget(&desk);
        dc.BeginDraw();
        dc.Clear(Some(&D2D1_COLOR_F { r: 0.55, g: 0.72, b: 0.86, a: 1.0 }));
        for (x, y, r, b, c) in [(0.08, 0.1, 0.6, 0.75, 0.97), (0.45, 0.3, 0.93, 0.9, 0.2)] {
            let brush = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: c, g: c, b: c, a: 1.0 }, None)?;
            dc.FillRectangle(&D2D_RECT_F { left: x * w, top: y * h, right: r * w, bottom: b * h }, &brush);
        }
        dc.DrawBitmap(&over, None, 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None);
        dc.EndDraw(None, None)?;
        println!("{}: the way in lasts {:.2} s", design.id(), way.seconds(calm));
        let copy = dc.CreateBitmap(size, None, 0, &props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW))?;
        copy.CopyFromBitmap(None, &desk, None)?;
        let map = copy.Map(D2D1_MAP_OPTIONS_READ)?;
        let bgra = (0..px.1).flat_map(|y| std::slice::from_raw_parts(map.bits.add((y * map.pitch) as usize), (px.0 * 4) as usize).to_vec()).collect();
        copy.Unmap()?;
        Ok(Pixels { w: px.0, h: px.1, bgra })
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [which, out, rest @ ..] = &args[..] else { panic!("shot <design|all> <out.png> [options]; the top of shot.rs lists them") };
    let mut px = (2560, 1600);
    let mut at = Moment::default();
    let mut dead = false;
    let mut way: Option<f32> = None;
    let mut layers = Layers::default();
    let mut facts = Facts {
        now: Clock { year: 2026, month: 12, day: 22, weekday: 2, hour: 10, minute: 24, second: 10, ms: 0 },
        hour24: false,
        weather: Some(Weather { degrees: 14, sky: "Clear".into() }),
        song: Some(Song { title: "Song title".into(), artist: "Artist".into() }),
        meeting: Some("11:00".into()),
        battery: Some(Battery { percent: 82, charging: false }),
    };
    let mut i = rest.iter();
    while let Some(o) = i.next() {
        let mut value = || i.next().expect("that option needs a value").as_str();
        let pair = |s: &str, by: char| s.split_once(by).map(|(a, b)| (a.parse::<f32>().expect("a number"), b.parse::<f32>().expect("a number"))).expect("two numbers");
        match o.as_str() {
            "--size" => px = { let (w, h) = pair(value(), 'x'); (w as u32, h as u32) },
            "--time" => {
                let t: Vec<u8> = value().split(':').map(|n| n.parse().expect("a number")).collect();
                (facts.now.hour, facts.now.minute, facts.now.second) = (t[0], t[1], *t.get(2).unwrap_or(&10));
            }
            "--date" => {
                let t: Vec<i32> = value().split('-').map(|n| n.parse().expect("a number")).collect();
                (facts.now.year, facts.now.month, facts.now.day, facts.now.weekday) = (t[0] as u16, t[1] as u8, t[2] as u8, weekday(t[0], t[1], t[2]));
            }
            "--24" => facts.hour24 = true,
            "--at" => match value() {
                "rest" => {}
                "still" => dead = true,
                s => match s.split_once('=') {
                    Some(("shown", s)) => at.shown = s.parse().expect("a number"),
                    Some(("in", s)) => way = Some(s.parse().expect("seconds")),
                    _ => at.opening = Some(s.parse().expect("seconds")),
                },
            },
            "--clock" => at.time = value().parse().expect("seconds"),
            "--nudge" => at.nudge = pair(value(), ','),
            "--hint" => at.hint = 1.0,
            "--calm" => at.still = true,
            "--bare" => (facts.weather, facts.song, facts.meeting, facts.battery) = (None, None, None, None),
            "--long" => {
                facts.weather = Some(Weather { degrees: -14, sky: "Heavy thunderstorms".into() });
                facts.song = Some(Song { title: "The very long name of a song that goes on and on".into(), artist: "An artist with a long name too".into() });
                facts.battery = Some(Battery { percent: 100, charging: true });
            }
            "--ground" => layers.ground = if value() == "clear" { Ground::Clear } else { Ground::Wallpaper },
            "--back" => layers.back = Some(load(value())),
            "--front" => layers.front = Some(load(value())),
            o => panic!("no option {o}"),
        }
    }
    let gpu = nightsky_paint::Gpu::new()?;
    let all: Vec<Design> = if which == "all" { Design::ALL.into() } else { vec![Design::of_id(which).expect("no such design")] };
    for d in &all {
        let p = if let Some(t) = way {
            way_in(&gpu, *d, px, &layers, t, at.still)?
        } else if dead { still(*d, px, &layers)?
        } else { draw(&gpu, *d, px, &layers, &facts, &at)?
        };
        let to = if all.len() > 1 { out.replace(".png", &format!("-{}.png", d.id())) } else { out.clone() };
        save(&to, &p);
    }
    Ok(())
}
