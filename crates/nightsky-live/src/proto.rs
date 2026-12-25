//! What the background app says to the live host, and back.
//!
//! The host listens on one channel connection (kind `live`) and talks on a
//! second (kind `live-out`): a blocking read and a write can't share one.
//!
//! In: `{"op":"live","do":…}`
//! - `screens`: every screen as it should be: `screens: [{id, x, y, w, h,
//!   scene, mode: "run"|"hold"|"freeze", fps, scale}]`; a screen not listed
//!   has no live wallpaper; a scene `video:<path>` plays that video file;
//! - `look`: the theme and the PC (`screen`, `ink`, `accent`, `signal`,
//!   `cool` as `#rrggbb`, `grain`, `scanlines`, `snap`, `knob`, `sun_alt`,
//!   `sun_az`);
//! - `still`: `{id}`, write a still of that screen now;
//! - `video`: how videos play: `sound`, `volume` (0–1), `fit`: "fill"|"fit";
//! - `quit`.
//!
//! Out: `{"op":"live_note","note":…}`: `ready`, `first_frame {id}`,
//! `still {id, path, ok, freeze}`, `trouble {said}`.

use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Run,
    Hold,
    Freeze,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scene: String,
    pub mode: Mode,
    pub fps: u32,
    pub scale: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub colours: [Option<[f32; 4]>; 5],
    pub grain: f32,
    pub scanlines: f32,
    pub snap: bool,
    pub knob: f32,
    pub sun_alt: f32,
    pub sun_az: f32,
}

/// How a video meets its screen: cropped to cover it, or whole with bars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    #[default]
    Fill,
    Fit,
}

/// How videos play.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VideoLook {
    pub sound: bool,
    pub volume: f32,
    pub fit: Fit,
}

impl Default for VideoLook {
    fn default() -> VideoLook {
        VideoLook { sound: false, volume: 0.3, fit: Fit::Fill }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum In {
    Screens(Vec<Screen>),
    Look(Look),
    Still(String),
    Video(VideoLook),
    Quit,
}

pub fn parse(v: &Value) -> Option<In> {
    if v.get("op").and_then(Value::as_str) != Some("live") {
        return None;
    }
    let num = |v: &Value, k: &str, d: f64| v.get(k).and_then(Value::as_f64).unwrap_or(d);
    match v.get("do").and_then(Value::as_str)? {
        "screens" => {
            let list = v.get("screens")?.as_array()?;
            let screens = list
                .iter()
                .filter_map(|s| {
                    let scene = s.get("scene")?.as_str()?.to_string();
                    if crate::scenes::entry(&scene).is_none() && crate::video::path_of(&scene).is_none() {
                        return None;
                    }
                    let (w, h) = (num(s, "w", 0.0) as i32, num(s, "h", 0.0) as i32);
                    if w <= 0 || h <= 0 || w > 16_384 || h > 16_384 {
                        return None;
                    }
                    Some(Screen {
                        id: s.get("id")?.as_str()?.to_string(),
                        x: num(s, "x", 0.0) as i32,
                        y: num(s, "y", 0.0) as i32,
                        w,
                        h,
                        scene,
                        mode: match s.get("mode").and_then(Value::as_str) {
                            Some("run") => Mode::Run,
                            Some("freeze") => Mode::Freeze,
                            _ => Mode::Hold,
                        },
                        fps: (num(s, "fps", 30.0) as u32).min(240),
                        scale: (num(s, "scale", 1.0) as f32).clamp(0.25, 1.0),
                    })
                })
                .collect();
            Some(In::Screens(screens))
        }
        "look" => {
            let c = |k: &str| v.get(k).and_then(Value::as_str).and_then(crate::scenes::colour);
            Some(In::Look(Look {
                colours: [c("screen"), c("ink"), c("accent"), c("signal"), c("cool")],
                grain: num(v, "grain", 0.0).clamp(0.0, 1.0) as f32,
                scanlines: num(v, "scanlines", 0.0).clamp(0.0, 1.0) as f32,
                snap: v.get("snap").and_then(Value::as_bool).unwrap_or(false),
                knob: num(v, "knob", 0.5).clamp(0.0, 1.0) as f32,
                sun_alt: num(v, "sun_alt", 30.0) as f32,
                sun_az: num(v, "sun_az", 180.0) as f32,
            }))
        }
        "still" => Some(In::Still(v.get("id")?.as_str()?.to_string())),
        "video" => Some(In::Video(VideoLook {
            sound: v.get("sound").and_then(Value::as_bool).unwrap_or(false),
            volume: num(v, "volume", 0.3).clamp(0.0, 1.0) as f32,
            fit: if v.get("fit").and_then(Value::as_str) == Some("fit") { Fit::Fit } else { Fit::Fill },
        })),
        "quit" => Some(In::Quit),
        _ => None,
    }
}

pub fn note(name: &str, rest: Value) -> Value {
    let mut v = json!({ "op": "live_note", "note": name });
    if let (Some(o), Some(r)) = (v.as_object_mut(), rest.as_object()) {
        for (k, x) in r {
            o.insert(k.clone(), x.clone());
        }
    }
    v
}

/// A screen's key for the desktop layer: a stable hash of its id.
pub fn key_of(id: &str) -> u64 {
    // FNV-1a: stable across runs, unlike the std hasher.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in id.to_ascii_lowercase().replace('/', "\\").bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screens_are_read_and_checked() {
        let v = json!({ "op": "live", "do": "screens", "screens": [
            { "id": "\\\\?\\DISPLAY#A", "x": -2560, "y": 0, "w": 2560, "h": 1600, "scene": "aurora", "mode": "run", "fps": 30, "scale": 0.5 },
            { "id": "B", "w": 1920, "h": 1080, "scene": "nope", "mode": "run" },
            { "id": "C", "w": 0, "h": 1080, "scene": "mesh" },
            { "id": "D", "w": 800, "h": 600, "scene": "hud", "mode": "weird", "scale": 9 },
            { "id": "E", "w": 800, "h": 600, "scene": "video:E:\\clip.mp4", "mode": "run" },
            { "id": "F", "w": 800, "h": 600, "scene": "video:", "mode": "run" }
        ]});
        let In::Screens(s) = parse(&v).unwrap() else { panic!() };
        assert_eq!(s.len(), 3);
        assert_eq!(s[2].scene, "video:E:\\clip.mp4");
        assert_eq!((s[0].x, s[0].mode, s[0].fps, s[0].scale), (-2560, Mode::Run, 30, 0.5));
        assert_eq!((s[1].mode, s[1].scale), (Mode::Hold, 1.0));
        assert_eq!(parse(&json!({ "op": "other", "do": "quit" })), None);
        assert_eq!(parse(&json!({ "op": "live", "do": "quit" })), Some(In::Quit));
        let In::Video(v) = parse(&json!({ "op": "live", "do": "video", "sound": true, "volume": 4, "fit": "fit" })).unwrap() else { panic!() };
        assert_eq!(v, VideoLook { sound: true, volume: 1.0, fit: Fit::Fit });
        let In::Video(v) = parse(&json!({ "op": "live", "do": "video" })).unwrap() else { panic!() };
        assert_eq!(v, VideoLook::default());
    }

    #[test]
    fn looks_and_notes() {
        let In::Look(l) = parse(&json!({ "op": "live", "do": "look", "accent": "#FFB347", "grain": 3, "snap": true })).unwrap() else { panic!() };
        assert!(l.colours[2].is_some() && l.colours[0].is_none());
        assert_eq!((l.grain, l.snap, l.knob), (1.0, true, 0.5));
        let n = note("still", json!({ "id": "A", "ok": true }));
        assert_eq!(n["op"], "live_note");
        assert_eq!(n["note"], "still");
        assert_eq!(n["id"], "A");
    }

    #[test]
    fn keys_are_stable_and_slash_blind() {
        assert_eq!(key_of(r"\\?\DISPLAY#A"), key_of("//?/display#a"));
        assert_ne!(key_of("A"), key_of("B"));
        assert_eq!(key_of("A"), 0xaf63_dc4c_8601_ec8c);
    }
}
