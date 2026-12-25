//! A transition played over and over without changing anything: the
//! picker's preview, full screen over it (a cover on its screen) or small
//! inside a card (drawn off screen and handed back frame by frame). It never
//! tells Windows anything.
//!
//! It plays forward, rests on the new picture, then plays again with the
//! two pictures swapped, so it never cuts back to the start.

use super::effects::Effect;

/// How long it rests on each picture between plays, in seconds.
pub const REST: f64 = 0.6;
/// The small preview's frames a second (each is read back from the card).
pub const MINI_FPS: f64 = 30.0;
/// The small preview's longest side, in pixels: a card's own size, at most.
pub const MINI_PX: u32 = 1280;

/// Where a preview plays.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// Full screen on this monitor (its id and its rectangle).
    Screen { monitor: String, rect: (i32, i32, i32, i32) },
    /// Off screen at this size, read back for a card.
    Card { w: u32, h: u32 },
}

/// A preview asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    /// The picture it plays from (the wallpaper in use), if any.
    pub from: Option<String>,
    pub to: String,
    pub effect: Option<Effect>,
    pub place: Place,
}

/// Where a preview is `t` seconds in: the transition's progress (0 to 1,
/// before easing) and whether this play runs from the new picture back to
/// the old one.
pub fn lap(t: f64, seconds: f64, rest: f64) -> (f64, bool) {
    let seconds = seconds.max(0.05);
    let period = seconds + rest.max(0.0);
    let t = t.max(0.0);
    let n = (t / period).floor();
    let within = t - n * period;
    ((within / seconds).min(1.0), n as u64 % 2 == 1)
}

/// The size a card's preview is drawn at: the card's shape, at most
/// [`MINI_PX`] on its longest side.
pub fn mini_size(w: f32, h: f32) -> (u32, u32) {
    let (w, h) = (w.max(1.0), h.max(1.0));
    let s = (MINI_PX as f32 / w.max(h)).min(1.0);
    (((w * s).round() as u32).max(16), ((h * s).round() as u32).max(16))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_plays_rests_and_plays_back_without_a_cut() {
        assert_eq!(lap(0.0, 1.0, 0.5), (0.0, false));
        assert_eq!(lap(0.5, 1.0, 0.5), (0.5, false));
        assert_eq!(lap(1.2, 1.0, 0.5), (1.0, false), "resting on the new picture");
        assert_eq!(lap(1.5, 1.0, 0.5), (0.0, true), "then from the new back to the old");
        assert_eq!(lap(2.0, 1.0, 0.5), (0.5, true));
        assert_eq!(lap(3.0, 1.0, 0.5), (0.0, false), "and round again");
        // Where a play ends, the next begins on the same picture: the end of
        // a forward play shows the new picture, as the start of a back one does.
        let (end, back) = lap(1.49, 1.0, 0.5);
        assert!(end == 1.0 && !back);
        assert_eq!(lap(-1.0, 1.0, 0.5), (0.0, false));
        assert!(lap(0.01, 0.0, 0.0).0 <= 1.0, "a zero length doesn't divide by nothing");
    }

    #[test]
    fn a_cards_preview_keeps_its_shape_and_stays_small() {
        assert_eq!(mini_size(1120.0, 700.0), (1120, 700));
        assert_eq!(mini_size(2560.0, 1600.0), (1280, 800));
        assert_eq!(mini_size(300.0, 200.0), (300, 200), "never larger than the card");
        assert_eq!(mini_size(0.0, 0.0), (16, 16));
    }
}
