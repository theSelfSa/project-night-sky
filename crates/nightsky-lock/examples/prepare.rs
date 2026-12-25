//! Prepares a folder by hand, for looking at a design in the small window:
//! `cargo run -p nightsky-lock --example prepare -- <design> <picture> <folder> [width height [own|wallpaper|clear]]`,
//! then `nightsky-lock.exe small <folder>` (a debug build).

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use nightsky_lock::{fit, pack};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use nightsky_lockart::{Design, Ground, Layers, Pixels, Song, Weather};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [design, picture, folder, size @ ..] = &args[..] else { return Err("prepare <design> <picture> <folder> [width height]".into()) };
    let screen = match size {
        [w, h, ..] => (w.parse().map_err(|_| "width")?, h.parse().map_err(|_| "height")?),
        _ => (960, 600),
    };
    let ground = match size.get(2).map(String::as_str) {
        Some("wallpaper") => Ground::Wallpaper,
        Some("clear") => Ground::Clear,
        _ => Ground::Own,
    };
    let design = Design::of_id(design).ok_or("no such design")?;
    // SAFETY: this thread only decodes with it, and ends with the program.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().map_err(|e| e.to_string())?;
    let read = nightsky_win::picture::decode(picture, |w, h| fit::filling((w, h), screen))?;
    let back = fit::middle(&Pixels { w: read.width, h: read.height, bgra: read.pixels }, screen).ok_or("no picture")?;
    let layers = Layers { back: Some(back), front: None, ground };
    let folder = Path::new(folder);
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    pack::write_scene(folder, design, &layers).map_err(|e| e.to_string())?;
    let until = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) + 3600;
    let told = pack::Told {
        hour24: true,
        still: false,
        battery: true,
        weather: Some(pack::Until { what: Weather { degrees: 14, sky: "Light rain".into() }, until }),
        song: Some(pack::Until { what: Song { title: "A song".into(), artist: "Someone".into() }, until }),
        meeting: Some(pack::Until { what: "11:00".into(), until }),
        moves: Some(pack::Until { what: (), until }),
    };
    pack::write_facts(folder, &told).map_err(|e| e.to_string())
}
