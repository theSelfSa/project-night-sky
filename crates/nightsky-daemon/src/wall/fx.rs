//! Every wallpaper transition: what it needs of the two pictures, what it
//! costs, and what plays instead when a picture is live or on battery saver;
//! and how a theme, the speed and motion settings, Calm, battery saver and
//! live wallpapers choose the one that plays and how long it takes. Every
//! entry has its own shader (a test says so): none quietly plays another.

use nightsky_theme::{Motion, WallTransition as T};

/// What a transition needs of the pictures under the cover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A mask over whatever is underneath, plus drawn decoration: works when
    /// either picture is live (Wallpaper Engine, video).
    Reveal,
    /// Draws only the old picture, with a growing hole: works when the new
    /// one is live.
    Consume,
    /// Needs both pictures' pixels.
    Both,
}

/// Its cost on the graphics card at 4K: L about 0.3 ms, M about 1 ms, H 3–6 ms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cost {
    Light,
    Medium,
    Heavy,
}

/// One transition.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub t: T,
    pub kind: Kind,
    pub cost: Cost,
    /// What plays instead when a picture is live (a reveal) or on battery
    /// saver (lighter).
    pub reveal: T,
    /// Its length at Glide, in seconds.
    pub seconds: f64,
}

const fn e(t: T, kind: Kind, cost: Cost, reveal: T, seconds: f64) -> Entry {
    Entry { t, kind, cost, reveal, seconds }
}

use Cost::{Heavy as H, Light as L, Medium as M};
use Kind::{Both as B, Consume as C, Reveal as R};

/// The catalogue. Every entry is Project Night Sky's own.
pub const ALL: &[Entry] = &[
    e(T::Fade, R, L, T::Fade, 0.7),
    e(T::Dip, R, L, T::Dip, 0.8),
    e(T::SoftWipe, R, L, T::SoftWipe, 0.8),
    e(T::Iris, R, L, T::Iris, 0.8),
    e(T::FormIris, R, L, T::FormIris, 0.85),
    e(T::ClockSweep, R, L, T::ClockSweep, 0.9),
    e(T::Blinds, R, L, T::Blinds, 0.85),
    e(T::CheckerWave, R, L, T::CheckerWave, 0.9),
    e(T::Develop, R, L, T::Develop, 1.0),
    e(T::NoiseDissolve, R, M, T::NoiseDissolve, 0.9),
    e(T::Halftone, R, M, T::Halftone, 0.9),
    e(T::Dither, R, L, T::Dither, 0.8),
    e(T::Hive, R, M, T::Hive, 0.95),
    e(T::BlastDoors, C, M, T::Iris, 1.0),
    e(T::Aperture, R, M, T::Aperture, 0.85),
    e(T::InkBleed, R, M, T::InkBleed, 1.1),
    e(T::Brush, R, M, T::Brush, 1.1),
    e(T::Hanko, R, M, T::Hanko, 1.2),
    e(T::GlitchTear, B, M, T::NoiseDissolve, 0.7),
    e(T::Pixelate, B, L, T::Dither, 0.8),
    e(T::Crt, B, L, T::Iris, 0.9),
    e(T::Cube, B, L, T::SoftWipe, 0.95),
    e(T::Slash, B, M, T::Blinds, 0.9),
    e(T::Push, B, L, T::SoftWipe, 0.75),
    e(T::ZoomThrough, B, H, T::Iris, 0.9),
    e(T::Rebuild, R, H, T::NoiseDissolve, 1.2),
    e(T::ImpactFrames, B, L, T::Dip, 0.8),
    e(T::Dust, C, H, T::NoiseDissolve, 1.2),
    e(T::Burn, R, M, T::NoiseDissolve, 1.1),
    e(T::Hyperspace, B, M, T::Iris, 0.9),
    e(T::GravityLens, B, M, T::Iris, 1.0),
    e(T::Datamosh, B, M, T::NoiseDissolve, 0.9),
    e(T::Ripple, B, L, T::Iris, 1.0),
    e(T::Freeze, R, M, T::Dither, 1.2),
    e(T::WhipPan, B, M, T::SoftWipe, 0.6),
    e(T::Warp, B, M, T::Iris, 0.9),
    e(T::Breathe, R, L, T::Fade, 1.2),
    e(T::SpeedLines, R, L, T::Dip, 0.8),
];

/// Whether it has a shader (the build lists them; see `shaders`).
pub fn built(t: T) -> bool {
    super::shaders::find(t.id()).is_some()
}

pub fn entry(t: T) -> &'static Entry {
    ALL.iter().find(|e| e.t == t).unwrap_or(&ALL[0])
}

/// What plays for `t`: itself (every entry is built), else its reveal, then
/// that one's, then Fade.
pub fn stand_in(t: T) -> T {
    let mut t = t;
    for _ in 0..4 {
        if built(t) {
            return t;
        }
        t = entry(t).reveal;
    }
    T::Fade
}

/// How a transition's progress is eased.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    /// Glide: cubic in and out, no bounce.
    Cubic,
    /// Quick: exponential out.
    Expo,
    /// Heavy: a slow start and a hard landing.
    Heavy,
}

impl Ease {
    /// 0 stays 0 and 1 stays 1, exactly (the shaders' contract).
    pub fn at(self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        if t >= 1.0 {
            return 1.0;
        }
        match self {
            Self::Cubic => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
                }
            }
            Self::Expo => 1.0 - 2f64.powf(-10.0 * t),
            Self::Heavy => t * t * (2.2 - 1.2 * t),
        }
    }
}

/// How quick changes are (`[wallpaper] speed`): the theme's transition
/// plays either way, only its length changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Speed {
    /// A dial or key change in 0.4 to 0.5 s, the picker's in 0.45 to 0.7 s.
    #[default]
    Snappy,
    /// Each transition's own length.
    Normal,
    /// Half as long again.
    Cinematic,
}

impl Speed {
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "normal" => Self::Normal,
            "cinematic" => Self::Cinematic,
            _ => Self::Snappy,
        }
    }
}

/// Snappy's lengths at the theme's pace, (shortest, longest): a quick
/// change (the dial, a key, the timer) and any other (the picker).
pub const SNAPPY_QUICK: (f64, f64) = (0.4, 0.5);
pub const SNAPPY: (f64, f64) = (0.45, 0.7);
/// The most heavy motion lengthens a change by.
pub const HEAVY: f64 = 1.15;

/// Where the transition starts from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Origin {
    /// The transition's own choice (the pointer when it can, else the centre).
    #[default]
    Auto,
    Centre,
    Pointer,
    /// The picker's focused card, or the dial's place on screen.
    Dial,
    /// The dock's side.
    Dock,
}

impl Origin {
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "centre" | "center" => Self::Centre,
            "pointer" => Self::Pointer,
            "dial" => Self::Dial,
            "dock" => Self::Dock,
            _ => Self::Auto,
        }
    }

    #[cfg(test)]
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Centre => "centre",
            Self::Pointer => "pointer",
            Self::Dial => "dial",
            Self::Dock => "dock",
        }
    }
}

/// What the moment is like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub motion: Motion,
    pub calm: bool,
    /// Windows' "Animation effects" is on.
    pub animations: bool,
    pub battery_saver: bool,
    /// "Lighter on battery" (on by default).
    pub lighter_on_battery: bool,
    /// The old or the new picture is live (Wallpaper Engine, video).
    pub live_from: bool,
    pub live_to: bool,
    /// A quick change (dial next, rotation, hotkey): shorter.
    pub quick: bool,
    /// The user's duration setting, 0.5 to 2.
    pub scale: f64,
    /// How quick changes are.
    pub speed: Speed,
    /// The theme writes kanji (Hanko's seal is one).
    pub kanji: bool,
    /// No graphics card, a remote session, locked or a full-screen app.
    pub no_motion: bool,
}

impl Default for Moment {
    fn default() -> Self {
        Self {
            motion: Motion::Glide,
            calm: false,
            animations: true,
            battery_saver: false,
            lighter_on_battery: true,
            live_from: false,
            live_to: false,
            quick: false,
            scale: 1.0,
            // Tests start from each transition's own length.
            speed: Speed::Normal,
            kanji: true,
            no_motion: false,
        }
    }
}

/// What plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    pub t: T,
    pub seconds: f64,
    pub ease: Ease,
    /// Cel stepping: the mask holds in this many steps (0 is smooth).
    pub steps: u32,
    /// A 2 px jolt on landing.
    pub judder: bool,
}

/// The transition that plays when `want` is asked for in `moment`; none
/// means the picture changes at once.
pub fn choose(want: T, moment: &Moment) -> Option<Choice> {
    if moment.no_motion || (moment.calm && !moment.animations) {
        return None;
    }
    if moment.calm {
        return Some(Choice { t: T::Fade, seconds: 0.2, ease: Ease::Cubic, steps: 0, judder: false });
    }
    let mut t = want;
    if t == T::Hanko && !moment.kanji {
        t = T::InkBleed;
    }
    t = stand_in(t);
    // A live picture can't be drawn by us: masks only.
    let live = moment.live_from || moment.live_to;
    let kind = entry(t).kind;
    if (live && kind == Kind::Both) || (moment.live_from && kind == Kind::Consume) {
        t = stand_in(entry(t).reveal);
        if moment.live_from && entry(t).kind != Kind::Reveal {
            t = T::Fade;
        }
    }
    let lighter = moment.battery_saver && moment.lighter_on_battery;
    if lighter && entry(t).cost != Cost::Light {
        let r = stand_in(entry(t).reveal);
        t = if entry(r).cost == Cost::Light { r } else { T::Fade };
    }
    let (times, ease) = match moment.motion {
        Motion::Snap => (0.85, Ease::Cubic),
        Motion::Heavy => (HEAVY, Ease::Heavy),
        Motion::Glide => (1.0, Ease::Cubic),
        Motion::Quick => (0.7, Ease::Expo),
    };
    let own = entry(t).seconds;
    let mut seconds = match moment.speed {
        Speed::Snappy => {
            // Within its range whatever the transition; quicker motion stays
            // inside it, heavy motion lands up to HEAVY later.
            let (lo, hi) = if moment.quick { SNAPPY_QUICK } else { SNAPPY };
            let share = if moment.quick { 0.5 } else { 0.65 };
            (own * share * times.min(1.0)).clamp(lo, hi) * times.max(1.0)
        }
        Speed::Normal => own * times * if moment.quick { 0.6 } else { 1.0 },
        Speed::Cinematic => own * times * 1.5 * if moment.quick { 0.8 } else { 1.0 },
    } * moment.scale.clamp(0.5, 2.0);
    if lighter {
        seconds *= 0.7;
    }
    let steps = if moment.motion == Motion::Snap { (seconds * 12.0).round().max(2.0) as u32 } else { 0 };
    Some(Choice { t, seconds, ease, steps, judder: moment.motion == Motion::Heavy })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_transition_is_in_the_catalogue_once_with_its_fields() {
        for t in T::ALL {
            let found: Vec<&Entry> = ALL.iter().filter(|e| e.t == *t).collect();
            assert_eq!(found.len(), 1, "{t:?}");
            let e = found[0];
            assert!(e.seconds > 0.2 && e.seconds < 2.0, "{t:?}");
            // Its stand-in under a live picture is a reveal.
            assert_eq!(entry(e.reveal).kind, Kind::Reveal, "{t:?} falls back to {:?}", e.reveal);
        }
        assert_eq!(ALL.len(), T::ALL.len());
    }

    #[test]
    fn every_transition_has_its_own_shader() {
        for t in T::ALL {
            assert!(built(*t), "{t:?} has no shader: give it one or take it out of the vocabulary");
            assert_eq!(stand_in(*t), *t);
            assert_eq!(choose(*t, &Moment { kanji: true, ..Moment::default() }).unwrap().t, *t, "{t:?}");
        }
    }

    #[test]
    fn every_theme_gets_a_built_transition() {
        for pack in nightsky_theme::builtins() {
            let theme = nightsky_theme::by_id(&pack.id);
            let c = choose(theme.wallpaper_transition, &Moment { motion: theme.motion, kanji: theme.kanji, ..Moment::default() }).unwrap();
            assert!(built(c.t), "{}: {:?}", pack.id, c.t);
        }
    }

    #[test]
    fn calm_fades_or_changes_at_once() {
        let calm = Moment { calm: true, ..Moment::default() };
        let c = choose(T::BlastDoors, &calm).unwrap();
        assert_eq!((c.t, c.seconds), (T::Fade, 0.2));
        assert_eq!(choose(T::BlastDoors, &Moment { animations: false, ..calm }), None);
        assert_eq!(choose(T::Iris, &Moment { no_motion: true, ..Moment::default() }), None);
    }

    #[test]
    fn battery_saver_plays_light_ones_shorter() {
        for t in T::ALL {
            let full = choose(*t, &Moment::default()).unwrap();
            let c = choose(*t, &Moment { battery_saver: true, ..Moment::default() }).unwrap();
            assert_eq!(entry(c.t).cost, Cost::Light, "{t:?} -> {:?}", c.t);
            assert!(c.seconds < full.seconds + 1e-9 || c.t != full.t);
            // Unless you said otherwise.
            let mine = choose(*t, &Moment { battery_saver: true, lighter_on_battery: false, ..Moment::default() }).unwrap();
            assert_eq!(mine.t, full.t);
        }
    }

    #[test]
    fn a_live_picture_gets_masks_only() {
        for t in T::ALL {
            let to_live = choose(*t, &Moment { live_to: true, ..Moment::default() }).unwrap();
            assert_ne!(entry(to_live.t).kind, Kind::Both, "{t:?}");
            let from_live = choose(*t, &Moment { live_from: true, ..Moment::default() }).unwrap();
            assert_eq!(entry(from_live.t).kind, Kind::Reveal, "{t:?}");
            assert!(built(from_live.t));
        }
    }

    #[test]
    fn the_new_transitions_play_as_themselves() {
        for t in [T::Burn, T::Freeze, T::WhipPan, T::Warp, T::Breathe, T::SpeedLines, T::InkBleed, T::Dust] {
            assert!(built(t), "{t:?}");
            assert_eq!(choose(t, &Moment::default()).unwrap().t, t);
        }
        // Into and out of a live wallpaper Ink bleed and Burn keep their own
        // look: they only uncover the new picture.
        for t in [T::InkBleed, T::Burn] {
            for m in [Moment { live_from: true, ..Moment::default() }, Moment { live_to: true, ..Moment::default() }] {
                assert_eq!(choose(t, &m).unwrap().t, t, "{t:?}");
            }
        }
        // Calm and no animations give a fade or nothing, whatever was asked.
        let calm = Moment { calm: true, ..Moment::default() };
        assert_eq!(choose(T::Warp, &calm).unwrap().t, T::Fade);
        assert_eq!(choose(T::Warp, &Moment { animations: false, ..calm }), None);
    }

    #[test]
    fn motion_sets_length_and_feel() {
        let at = |m| choose(T::Iris, &Moment { motion: m, ..Moment::default() }).unwrap();
        let glide = at(Motion::Glide).seconds;
        assert!((at(Motion::Snap).seconds - glide * 0.85).abs() < 1e-9);
        assert!((at(Motion::Heavy).seconds - glide * HEAVY).abs() < 1e-9);
        assert!((at(Motion::Quick).seconds - glide * 0.7).abs() < 1e-9);
        assert!(at(Motion::Snap).steps >= 2 && at(Motion::Glide).steps == 0);
        assert!(at(Motion::Heavy).judder && !at(Motion::Glide).judder);
        let quick = choose(T::Iris, &Moment { quick: true, ..Moment::default() }).unwrap();
        assert!((quick.seconds - glide * 0.6).abs() < 1e-9);
        let long = choose(T::Iris, &Moment { scale: 9.0, ..Moment::default() }).unwrap();
        assert!((long.seconds - glide * 2.0).abs() < 1e-9);
    }

    #[test]
    fn snappy_keeps_every_change_short_whatever_the_theme() {
        let snappy = Moment { speed: Speed::Snappy, ..Moment::default() };
        for t in T::ALL {
            for motion in [Motion::Glide, Motion::Snap, Motion::Quick, Motion::Heavy] {
                let quick = choose(*t, &Moment { quick: true, motion, ..snappy }).unwrap();
                let picked = choose(*t, &Moment { motion, ..snappy }).unwrap();
                // Heavy motion only lengthens it, by at most HEAVY.
                let most = if motion == Motion::Heavy { HEAVY } else { 1.0 };
                assert!(quick.seconds >= SNAPPY_QUICK.0 - 1e-9 && quick.seconds <= SNAPPY_QUICK.1 * most + 1e-9, "{t:?} {motion:?}: {}", quick.seconds);
                assert!(picked.seconds >= SNAPPY.0 - 1e-9 && picked.seconds <= SNAPPY.1 * most + 1e-9, "{t:?} {motion:?}: {}", picked.seconds);
                // The theme's transition plays, only shorter.
                assert_eq!(quick.t, choose(*t, &Moment { motion, quick: true, ..Moment::default() }).unwrap().t);
            }
        }
        // Normal is each one's own length; Cinematic half as long again.
        let normal = choose(T::Iris, &Moment::default()).unwrap().seconds;
        let cinematic = choose(T::Iris, &Moment { speed: Speed::Cinematic, ..Moment::default() }).unwrap().seconds;
        assert!((cinematic - normal * 1.5).abs() < 1e-9);
        assert_eq!(Speed::from_name(" Cinematic "), Speed::Cinematic);
        assert_eq!(Speed::from_name("whatever"), Speed::Snappy);
    }

    #[test]
    fn hanko_needs_kanji() {
        let c = choose(T::Hanko, &Moment { kanji: false, ..Moment::default() }).unwrap();
        assert_ne!(c.t, T::Hanko);
    }

    #[test]
    fn easing_keeps_the_ends_exact() {
        for e in [Ease::Cubic, Ease::Expo, Ease::Heavy] {
            assert_eq!(e.at(0.0), 0.0);
            assert_eq!(e.at(1.0), 1.0);
            let mut last = 0.0;
            for i in 1..=100 {
                let v = e.at(i as f64 / 100.0);
                assert!(v >= last - 1e-12 && v <= 1.0, "{e:?}");
                last = v;
            }
        }
    }

    #[test]
    fn origins_round_trip() {
        for o in [Origin::Auto, Origin::Centre, Origin::Pointer, Origin::Dial, Origin::Dock] {
            assert_eq!(Origin::from_name(o.name()), o);
        }
    }
}
