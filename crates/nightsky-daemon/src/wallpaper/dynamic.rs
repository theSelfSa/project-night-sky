//! Dynamic sets: pictures that follow the time of day or the real sun, in
//! Project Night Sky's own `dynamic.json`:
//!
//! ```json
//! { "kind": "time",  "blend": true, "frames": [{ "file": "dawn.jpg", "at": "06:30" }, …] }
//! { "kind": "solar", "blend": true, "frames": [{ "file": "a.jpg", "alt": -12.0, "az": 80.0 }, …] }
//! ```
//!
//! File names are relative to the JSON's folder. Choosing a frame is pure;
//! blending between frames happens in the live host when it runs, otherwise
//! the frame just changes (Windows' own fade).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::solar::Sun;

#[derive(Clone, Debug, PartialEq)]
pub enum At {
    /// Minutes after local midnight.
    Time(u32),
    /// Where the sun is in this frame.
    Sun { alt: f64, az: f64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub file: PathBuf,
    pub at: At,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    pub frames: Vec<Frame>,
    pub blend: bool,
}

/// The frame to show and the next one with how far toward it (0–1): when
/// blending, show `from` at 1 − `toward` and `to` at `toward`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pick {
    pub from: usize,
    pub to: usize,
    pub toward: f64,
}

fn minutes_of(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Reads a `dynamic.json`. Frames whose time or sun is unreadable are skipped;
/// a set needs at least one frame.
pub fn parse(text: &str, folder: &Path) -> Result<Set, String> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    let kind = v["kind"].as_str().unwrap_or("time");
    let blend = v["blend"].as_bool().unwrap_or(true);
    let mut frames = Vec::new();
    for f in v["frames"].as_array().ok_or("no frames")? {
        let Some(file) = f["file"].as_str() else { continue };
        if file.contains("..") {
            continue;
        }
        let at = match kind {
            "solar" => match (f["alt"].as_f64(), f["az"].as_f64()) {
                (Some(alt), Some(az)) => At::Sun { alt, az },
                _ => continue,
            },
            _ => match f["at"].as_str().and_then(minutes_of) {
                Some(m) => At::Time(m),
                None => continue,
            },
        };
        frames.push(Frame { file: folder.join(file), at });
    }
    if frames.is_empty() {
        return Err("no usable frames".into());
    }
    Ok(Set { frames, blend })
}

/// Writes a set back as JSON (file names relative to `folder`).
pub fn to_json(set: &Set, folder: &Path) -> Value {
    let solar = set.frames.iter().any(|f| matches!(f.at, At::Sun { .. }));
    let frames: Vec<Value> = set
        .frames
        .iter()
        .map(|f| {
            let file = f.file.strip_prefix(folder).unwrap_or(&f.file).to_string_lossy().replace('\\', "/");
            match f.at {
                At::Time(m) => json!({ "file": file, "at": format!("{:02}:{:02}", m / 60, m % 60) }),
                At::Sun { alt, az } => json!({ "file": file, "alt": alt, "az": az }),
            }
        })
        .collect();
    json!({ "kind": if solar { "solar" } else { "time" }, "blend": set.blend, "frames": frames })
}

/// The frame for a time-of-day set at `minute` (local minutes after midnight).
/// Frames repeat every day: before the first one, the last one shows.
pub fn pick_time(set: &Set, minute: u32) -> Pick {
    let mut order: Vec<(u32, usize)> = set.frames.iter().enumerate().filter_map(|(i, f)| if let At::Time(m) = f.at { Some((m, i)) } else { None }).collect();
    order.sort();
    if order.is_empty() {
        return Pick { from: 0, to: 0, toward: 0.0 };
    }
    let n = order.len();
    let k = order.iter().rposition(|(m, _)| *m <= minute).unwrap_or(n - 1);
    let (m0, from) = order[k];
    let (m1, to) = order[(k + 1) % n];
    let span = (m1 + 1440 - m0) % 1440;
    let gone = (minute + 1440 - m0) % 1440;
    let toward = if span == 0 || !set.blend || n == 1 { 0.0 } else { (gone as f64 / span as f64).clamp(0.0, 1.0) };
    Pick { from, to: if n == 1 { from } else { to }, toward }
}

/// Great-circle distance between two sun positions, in degrees.
fn apart(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (a1, z1, a2, z2) = (a.0.to_radians(), a.1.to_radians(), b.0.to_radians(), b.1.to_radians());
    (a1.sin() * a2.sin() + a1.cos() * a2.cos() * (z1 - z2).cos()).clamp(-1.0, 1.0).acos().to_degrees()
}

/// The frame for a sun-driven set: the frame nearest the sun on the sky,
/// blended toward the second nearest. Azimuth keeps a morning frame apart from
/// an evening one at the same height.
pub fn pick_sun(set: &Set, sun: Sun) -> Pick {
    let mut d: Vec<(f64, usize)> =
        set.frames.iter().enumerate().filter_map(|(i, f)| if let At::Sun { alt, az } = f.at { Some((apart((alt, az), (sun.altitude, sun.azimuth)), i)) } else { None }).collect();
    d.sort_by(|a, b| a.0.total_cmp(&b.0));
    match d.as_slice() {
        [] => Pick { from: 0, to: 0, toward: 0.0 },
        [(_, i)] => Pick { from: *i, to: *i, toward: 0.0 },
        [(d0, i0), (d1, i1), ..] => {
            let toward = if set.blend && d0 + d1 > 1e-9 { d0 / (d0 + d1) } else { 0.0 };
            Pick { from: *i0, to: *i1, toward }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time_set(times: &[&str], blend: bool) -> Set {
        let frames = times.iter().enumerate().map(|(i, t)| json!({"file": format!("{i}.jpg"), "at": t})).collect::<Vec<_>>();
        parse(&json!({"kind": "time", "blend": blend, "frames": frames}).to_string(), Path::new("C:/sets/day")).unwrap()
    }

    #[test]
    fn reads_and_writes_the_format() {
        let s = time_set(&["06:30", "12:00", "19:45"], true);
        assert_eq!(s.frames.len(), 3);
        assert_eq!(s.frames[0].at, At::Time(390));
        assert_eq!(s.frames[0].file, Path::new("C:/sets/day").join("0.jpg"));
        let back = to_json(&s, Path::new("C:/sets/day"));
        assert_eq!(back["frames"][2]["at"], "19:45");
        assert_eq!(back["frames"][2]["file"], "2.jpg");
        assert_eq!(parse(&back.to_string(), Path::new("C:/sets/day")).unwrap(), s);
    }

    #[test]
    fn bad_frames_are_skipped_and_escapes_refused() {
        let text = r#"{"kind":"time","frames":[{"file":"a.jpg","at":"25:00"},{"file":"../x.jpg","at":"01:00"},{"file":"b.jpg","at":"07:05"}]}"#;
        let s = parse(text, Path::new("/s")).unwrap();
        assert_eq!(s.frames.len(), 1);
        assert!(parse(r#"{"kind":"time","frames":[]}"#, Path::new("/s")).is_err());
        assert!(parse("\u{feff}{\"frames\":[{\"file\":\"a.jpg\",\"at\":\"00:00\"}]}", Path::new("/s")).is_ok());
    }

    #[test]
    fn time_frames_wrap_round_midnight() {
        let s = time_set(&["19:00", "06:00", "12:00"], true);
        // 03:00 is between 19:00 (index 0) and 06:00 (index 1): 8 of 11 hours.
        let p = pick_time(&s, 180);
        assert_eq!((p.from, p.to), (0, 1));
        assert!((p.toward - 8.0 / 11.0).abs() < 1e-9);
        // Exactly at a frame: that frame, nothing of the next.
        let p = pick_time(&s, 720);
        assert_eq!((p.from, p.to, p.toward), (2, 0, 0.0));
        // Without blending the weight stays 0.
        let s = time_set(&["19:00", "06:00", "12:00"], false);
        assert_eq!(pick_time(&s, 180).toward, 0.0);
        let one = time_set(&["08:00"], true);
        assert_eq!(pick_time(&one, 5), Pick { from: 0, to: 0, toward: 0.0 });
    }

    #[test]
    fn sun_frames_tell_morning_from_evening() {
        let text = r#"{"kind":"solar","frames":[
            {"file":"dawn.jpg","alt":5,"az":90},{"file":"noon.jpg","alt":60,"az":180},
            {"file":"dusk.jpg","alt":5,"az":270},{"file":"night.jpg","alt":-30,"az":0}]}"#;
        let s = parse(text, Path::new("/s")).unwrap();
        let sun = |altitude, azimuth| Sun { altitude, azimuth, declination: 0.0, equation_of_time: 0.0 };
        assert_eq!(pick_sun(&s, sun(6.0, 95.0)).from, 0);
        assert_eq!(pick_sun(&s, sun(6.0, 265.0)).from, 2);
        assert_eq!(pick_sun(&s, sun(-40.0, 10.0)).from, 3);
        let p = pick_sun(&s, sun(55.0, 175.0));
        assert_eq!(p.from, 1);
        assert!(p.toward < 0.5);
    }
}
