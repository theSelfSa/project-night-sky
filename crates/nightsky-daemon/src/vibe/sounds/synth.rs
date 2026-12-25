//! The sounds themselves, worked out from a few sines and a knock of noise:
//! no files, nothing to license.

use std::f32::consts::TAU;

pub const RATE: u32 = 44_100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pack {
    Glass,
    Wood,
    Console,
}

impl Pack {
    pub fn parse(id: &str) -> Option<Self> {
        Some(match id.trim() {
            "glass" => Self::Glass,
            "wood" => Self::Wood,
            "console" => Self::Console,
            _ => return None,
        })
    }
}

/// What happened, as far as a sound goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A wheel opened.
    Open,
    /// An item was chosen on it.
    Choose,
    /// It shut without one.
    Close,
    Notice,
    Failed,
}

#[cfg(test)]
pub const EVENTS: [Event; 5] = [Event::Open, Event::Choose, Event::Close, Event::Notice, Event::Failed];

/// One tone: when it starts (ms), its pitch (Hz), how loud, how long it rings (ms).
type Tone = (f32, f32, f32, f32);

/// The notes of each event. The wheel's are quiet and short: they come often.
fn notes(event: Event) -> &'static [Tone] {
    match event {
        Event::Open => &[(0.0, 1046.5, 0.30, 70.0)],
        Event::Choose => &[(0.0, 1046.5, 0.34, 60.0), (38.0, 1568.0, 0.38, 100.0)],
        Event::Close => &[(0.0, 784.0, 0.24, 60.0)],
        Event::Notice => &[(0.0, 1174.7, 0.55, 150.0), (110.0, 1760.0, 0.55, 260.0)],
        Event::Failed => &[(0.0, 523.3, 0.55, 110.0), (120.0, 392.0, 0.55, 190.0)],
    }
}

/// What a struck thing rings with besides its note: (times the pitch, how loud, how long).
fn partials(pack: Pack) -> &'static [(f32, f32, f32)] {
    match pack {
        Pack::Glass => &[(1.0, 0.62, 1.0), (2.76, 0.26, 0.5), (5.4, 0.12, 0.25)],
        Pack::Wood => &[(0.5, 0.75, 0.45), (1.37, 0.25, 0.2)],
        Pack::Console => &[(1.0, 0.72, 0.7), (3.0, 0.2, 0.7), (5.0, 0.08, 0.7)],
    }
}

/// One sound's samples, -1 to 1, starting and ending in silence.
pub fn samples(pack: Pack, event: Event) -> Vec<f32> {
    let ms = |x: f32| (x / 1000.0 * RATE as f32) as usize;
    let length = notes(event).iter().map(|(at, _, _, ring)| at + ring * 1.6).fold(0.0, f32::max);
    let mut out = vec![0.0f32; ms(length)];
    // Any steady noise will do, as long as it's the same one each time.
    let mut seed = 0x2545_F491u32;
    for &(at, pitch, loud, ring) in notes(event) {
        let start = ms(at);
        for (i, s) in out[start..].iter_mut().enumerate() {
            let t = i as f32 / RATE as f32;
            let struck = (t / 0.0025).min(1.0);
            for &(times, level, lasts) in partials(pack) {
                *s += (TAU * pitch * times * t).sin() * level * loud * struck * (-t * 1000.0 / (ring * lasts * 0.32)).exp();
            }
            if pack == Pack::Wood {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let noise = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
                *s += noise * 0.22 * loud * struck * (-t * 1000.0 / 3.5).exp();
            }
        }
    }
    // The last of it fades to nothing, so the end never clicks.
    let fade = ms(8.0).min(out.len());
    let from = out.len() - fade;
    for (i, s) in out[from..].iter_mut().enumerate() {
        *s *= 1.0 - (i + 1) as f32 / fade as f32;
    }
    out
}

/// A whole sound file in memory: 16 bits, one channel.
pub fn wav(pack: Pack, event: Event, volume: f32) -> Vec<u8> {
    let data: Vec<u8> = samples(pack, event).iter().flat_map(|s| (((s * volume).clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()).collect();
    let len = data.len() as u32;
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend(b"RIFF");
    out.extend((36 + len).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(len.to_le_bytes());
    out.extend(data);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACKS: [Pack; 3] = [Pack::Glass, Pack::Wood, Pack::Console];

    #[test]
    fn every_sound_is_short_clean_and_never_clips() {
        for pack in PACKS {
            for event in EVENTS {
                let s = samples(pack, event);
                let peak = s.iter().fold(0.0f32, |a, b| a.max(b.abs()));
                let ms = s.len() as f32 / RATE as f32 * 1000.0;
                let middle = s.iter().sum::<f32>() / s.len() as f32;
                let what = format!("{pack:?} {event:?}: peak {peak:.2}, {ms:.0} ms, middle {middle:.4}");
                assert!((0.1..=0.9).contains(&peak), "{what}");
                assert!(middle.abs() < 0.01, "{what}");
                let most = if matches!(event, Event::Notice | Event::Failed) { 600.0 } else { 220.0 };
                assert!(ms <= most, "{what}");
                // No click: it starts and ends at nothing, and never jumps.
                assert!(s[0].abs() < 0.001 && s.last().unwrap().abs() < 0.001, "{what}");
                if pack != Pack::Wood {
                    let jump = s.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
                    assert!(jump < 0.35, "{what}, jumps {jump:.2}");
                }
            }
        }
    }

    #[test]
    fn the_packs_differ_and_the_wheel_is_quieter_than_a_notice() {
        let loud = |p, e| samples(p, e).iter().fold(0.0f32, |a, b| a.max(b.abs()));
        for pack in PACKS {
            assert!(loud(pack, Event::Open) < loud(pack, Event::Notice));
        }
        assert_ne!(samples(Pack::Glass, Event::Choose), samples(Pack::Wood, Event::Choose));
        assert_ne!(samples(Pack::Glass, Event::Choose), samples(Pack::Console, Event::Choose));
    }

    #[test]
    fn the_file_says_what_it_holds() {
        let w = wav(Pack::Glass, Event::Open, 0.5);
        let n = samples(Pack::Glass, Event::Open).len() * 2;
        assert_eq!((&w[..4], &w[8..12], w.len()), (&b"RIFF"[..], &b"WAVE"[..], 44 + n));
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize, n);
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize, w.len() - 8);
        let peak = |w: &[u8]| w[44..].chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap();
        let full = wav(Pack::Glass, Event::Open, 1.0);
        assert!((f32::from(peak(&full)) / f32::from(peak(&w)) - 2.0).abs() < 0.01, "half the volume is half the size");
    }
}
