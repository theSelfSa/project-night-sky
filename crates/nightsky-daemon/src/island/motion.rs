//! How everything on the overlays moves: one table of springs and timings, and
//! the feel the theme puts on them. Nothing else names a stiffness or a duration
//! a person would notice (a test checks), so a part can't drift from its
//! neighbours, and a theme or the reduced motion setting reaches all of it.

use std::cell::Cell;

use nightsky_theme::Motion;

/// A spring's stiffness and damping.
pub type Preset = (f32, f32);

/// The bubble coming out: a visible, rubbery overshoot.
pub const SHAPE: Preset = (420.0, 26.0);
/// Fades and bars: quick, almost no overshoot.
pub const CONTENT: Preset = (520.0, 44.0);
/// Armour moving: stiff, with one small hard bounce as it locks home.
pub const PLATE: Preset = (980.0, 40.0);
/// Windows moving along the switcher's rail or its stack.
pub const SLIDE: Preset = (620.0, 40.0);
/// A plate rising under the pointer, and sinking back when it moves on.
pub const HOVER: Preset = (700.0, 46.0);
/// The cursor's travel to a new spot: stiff and all but critically damped, so
/// even its longest travel lands within one click's four held frames, kept in
/// its own time in every feel.
pub const RETICLE: Preset = (1400.0, 70.0);
/// A panel going away: quick and straight, with no bounce, as a flyout closes.
pub const CLOSE: Preset = (900.0, 60.0);
/// A part hitting its stop: stiff, with a short hard overshoot.
pub const PISTON: Preset = (900.0, 30.0);
/// The wheel's bezel clicking round a detent.
pub const DETENT: Preset = (800.0, 24.0);
/// An instrument's needle swinging to its reading: softer than a piston,
/// with the long overshoot and settle of a real needle.
pub const NEEDLE: Preset = (520.0, 16.0);
/// Start's sheet sinking back into the dock: stiff and critically damped,
/// sped up by the feel's pace but never given its bounce, and stiff enough
/// that in every feel it's gone before the same feel's rise is 90% up.
pub const SINK: Preset = (2500.0, 100.0);
/// Start's big panels arriving: critically damped in every feel, sped up by its
/// pace but never given its bounce, so a panel lands without overshoot and
/// stands (98% of the way) within about 120 ms.
pub const PANEL: Preset = (3600.0, 120.0);

/// Start's acts' slow springs, with no overshoot: the scan band's even
/// settle (about 2 s), the radar's turn (about 1.2 s) and a ring's extra
/// turn, and Tribunal's ring blip.
pub const SWEEP: Preset = (4.0, 4.0);
pub const SWEEP_TURN: Preset = (36.0, 12.0);
pub const BLIP: Preset = (100.0, 20.0);

/// Start's stage fading in as it opens, and out as it closes.
pub const BACKDROP_IN_MS: f32 = 120.0;
pub const BACKDROP_OUT_MS: f32 = 110.0;

/// How long a press stays lit.
pub const PRESS_MS: f32 = 300.0;
/// An app opening from the dock: a gravity bounce of two hops, the first taking
/// this long in Snap (up and down), the second this share of its time and this
/// share squared of its height.
pub const HOP_UP_MS: f32 = 360.0;
pub const HOP_KEEP: f32 = 0.5;
/// An app asking for attention: a pulse takes this long, it pulses this many
/// times, then holds.
pub const FLASH_MS: f32 = 1250.0;
pub const FLASH_PULSES: f32 = 3.0;
/// A notification cleared: it goes as Medium, and with Clear all each one
/// starts this much after the one above it (Snap; in each feel's times).
pub const CASCADE_MS: f32 = 40.0;
/// A notice stays at least this long when another comes in behind it.
pub const NOTICE_LEAST_MS: u64 = 1500;
/// A ring's big picture crossing over to the next one.
pub const SCREEN_MS: f32 = 140.0;
/// Something waiting on you pulses this long, then holds.
pub const NEEDS_PULSE_MS: f32 = 6000.0;
/// A pinned app dropped somewhere new waits this long for the new order.
pub const SETTLE_MS: f32 = 800.0;
/// How long the pointer can be gone from something before it closes.
pub const GRACE_MS: u64 = 350;
/// How long a picture takes to fade in once it has arrived.
pub const PICTURE_MS: f32 = 150.0;
/// A text caret's blink: shown this long, then hidden this long.
pub const CARET_MS: f32 = 530.0;
/// The blast doors: they fall shut as a Heavy close, hold this long (the feel's
/// ms) while the content changes behind them, and part as a Heavy open
/// ([`doors`]).
pub const DOORS_HOLD_MS: f32 = 30.0;

/// One frame "on twos": cel animation's 12 drawings a second.
const TWO: f32 = 83.0;

/// What a theme's motion does to everything above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    /// The theme's motion it was made from (its weight, [`super::mass`]).
    motion: Motion,
    /// How fast time runs for moving parts.
    pace: f32,
    /// How much a spring's bounce is held back.
    give: f32,
    /// Some parts move in held steps.
    held: bool,
    /// Reduced motion: nothing overshoots or holds, whatever the theme says.
    calm: bool,
}

impl Feel {
    fn of(motion: Motion, calm: bool) -> Self {
        let (pace, give, held) = match motion {
            Motion::Snap => (1.0, 1.0, true),
            Motion::Heavy => (0.8, 0.86, true),
            Motion::Glide => (0.85, 1.5, false),
            Motion::Quick => (1.25, 1.05, true),
        };
        if calm { Self { motion, pace: 1.0, give: 1.0, held: false, calm } } else { Self { motion, pace, give, held, calm } }
    }

    /// The theme's motion it was made from.
    pub fn motion(&self) -> Motion {
        self.motion
    }

    /// Reduced motion: things fade or arrive, and nothing runs for show.
    pub fn calm(&self) -> bool {
        self.calm
    }

    /// The stiffness and damping a spring really has.
    pub fn tuned(&self, (stiffness, damping): Preset) -> Preset {
        if self.calm {
            return (stiffness, 2.0 * stiffness.sqrt());
        }
        // Never a bounce on the way back into the dock, nor from a big
        // panel landing: always critically damped.
        if (stiffness, damping) == SINK || (stiffness, damping) == PANEL {
            return (stiffness * self.pace * self.pace, 2.0 * stiffness.sqrt() * self.pace);
        }
        (stiffness * self.pace * self.pace, damping * self.pace * self.give)
    }

    /// The stiffness and damping of a spring that keeps its own time (the
    /// cursor: input lands at once in every feel): as a snap feel has it, and
    /// calm as calm is.
    pub fn tuned_own(&self, (stiffness, damping): Preset) -> Preset {
        if self.calm { (stiffness, 2.0 * stiffness.sqrt()) } else { (stiffness, damping) }
    }

    /// Theme time back to real time.
    pub fn real(&self, ms: f32) -> f32 {
        ms / self.pace
    }

    /// Real time as a part with this feel lives it.
    pub fn ms(&self, ms: f32) -> f32 {
        ms * self.pace
    }

    /// `ms` held in steps, when this feel holds them.
    pub fn stepped(&self, ms: f32) -> f32 {
        if self.held { (ms / TWO).floor() * TWO } else { ms }
    }
}

thread_local! {
    static FEEL: Cell<Feel> = Cell::new(Feel::of(Motion::Snap, false));
}

/// The feel on this thread: everything on the overlays moves on one thread.
pub fn feel() -> Feel {
    FEEL.with(Cell::get)
}

/// The feel until it's dropped, then what it was.
pub struct Felt(Feel);

impl Drop for Felt {
    fn drop(&mut self) {
        FEEL.with(|f| f.set(self.0));
    }
}

/// A part with a look of its own moves as that does, for as long as this is kept.
#[must_use]
pub fn felt(motion: Motion) -> Felt {
    let was = feel();
    FEEL.with(|f| f.set(Feel::of(motion, was.calm)));
    Felt(was)
}

/// Sets the feel, from the theme's motion and the reduced motion setting.
pub fn set_feel(motion: Motion, calm: bool) {
    FEEL.with(|f| f.set(Feel::of(motion, calm)));
}

/// The blast doors at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Doors {
    /// How shut: 0 clear, 1 shut.
    pub closed: f32,
    /// They've met: what's behind them is the new content.
    pub met: bool,
    /// Their impact's light at the edges as they land (0 to its flash).
    pub flash: f32,
    /// Nothing about them changes any more.
    pub done: bool,
}

/// The blast doors `t` ms (real) after they began to shut: a Heavy close,
/// a hold, and a Heavy open that lands at the edges with its impact's light.
pub fn doors(t: f32) -> Doors {
    use super::mass::{Class, Move};
    let (shut, open) = (Move::new(Class::HeavyClose), Move::new(Class::HeavyOpen));
    let parting = t - shut.ms - feel().real(DOORS_HOLD_MS);
    let closed = if t < shut.ms { shut.at(t) } else if parting < 0.0 { 1.0 } else { 1.0 - open.at(parting) };
    Doors { closed, met: t >= shut.ms, flash: open.light(parting), done: parting >= open.end_ms() }
}

/// Reduced motion is on, from the setting or from Windows.
pub fn calm() -> bool {
    feel().calm()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A jolt or a shake does nothing with reduced motion, and moves it
    /// otherwise.
    #[test]
    fn a_jolt_or_a_shake_does_nothing_with_reduced_motion() {
        for calm in [true, false] {
            set_feel(Motion::Snap, calm);
            let (mut jolted, mut shaken) = (super::super::spring::Spring::heavy(0.0), super::super::spring::Spring::heavy(0.0));
            jolted.jolt(4.0);
            shaken.shake(21.0, 4);
            jolted.step(0.03);
            shaken.step(0.03);
            assert_eq!(jolted.value == 0.0 && shaken.value == 0.0, calm, "calm {calm}: {} {}", jolted.value, shaken.value);
        }
        set_feel(Motion::Snap, false);
    }

    #[test]
    fn snap_is_the_table_as_it_is_written() {
        set_feel(Motion::Snap, false);
        assert_eq!(feel().tuned(PLATE), PLATE);
        assert_eq!(feel().ms(100.0), 100.0);
    }

    #[test]
    fn a_theme_changes_how_things_move() {
        let settle = |motion| {
            set_feel(motion, false);
            let mut s = super::super::spring::Spring::unit(0.0, PLATE);
            s.to(1.0);
            let (mut peak, mut steps) = (0.0f32, 0);
            while !s.settled() && steps < 1000 {
                s.step(1.0 / 240.0);
                peak = peak.max(s.value);
                steps += 1;
            }
            (steps, peak)
        };
        let (snap, heavy, glide, quick) = (settle(Motion::Snap), settle(Motion::Heavy), settle(Motion::Glide), settle(Motion::Quick));
        assert!(heavy.0 > snap.0 && quick.0 < snap.0, "{heavy:?} {snap:?} {quick:?}");
        assert!(glide.1 <= snap.1, "{glide:?} {snap:?}");
        assert!(heavy.1 > snap.1, "it lands harder");
    }

    /// The needle's spring swings as the mockup has it, held on twos (at 0, 83,
    /// 166, 249, 332 and 415 ms) in each feel; PLATE and DETENT, from the same
    /// table, show the springs are stepped alike.
    #[test]
    fn the_needle_swings_as_the_mockup_has_it() {
        let table: [(Preset, [(Motion, [f32; 6]); 3]); 3] = [
            (NEEDLE, [(Motion::Snap, [0.0, 0.94, 1.27, 0.96, 0.94, 1.02]), (Motion::Glide, [0.0, 0.67, 1.12, 1.08, 0.99, 0.99]), (Motion::Heavy, [0.0, 0.74, 1.36, 1.15, 0.88, 0.92])]),
            (PLATE, [(Motion::Snap, [0.0, 0.95, 1.04, 1.0, 1.0, 1.0]), (Motion::Glide, [0.0, 0.68, 0.95, 0.99, 1.0, 1.0]), (Motion::Heavy, [0.0, 0.87, 1.11, 1.0, 0.99, 1.0])]),
            (DETENT, [(Motion::Snap, [0.0, 1.07, 1.10, 0.95, 1.01, 1.0]), (Motion::Glide, [0.0, 0.78, 1.07, 1.02, 1.0, 1.0]), (Motion::Heavy, [0.0, 0.92, 1.26, 0.97, 0.94, 1.02])]),
        ];
        let mut out = Vec::new();
        for (preset, feels) in table {
            for (motion, want) in feels {
                set_feel(motion, false);
                let mut s = super::super::spring::Spring::unit(0.0, preset);
                s.to(1.0);
                let mut got = [0.0f32; 6];
                let mut t = 0.0f32;
                for (k, slot) in got.iter_mut().enumerate() {
                    let at = k as f32 * 0.083;
                    while t < at - 1e-6 {
                        s.step(0.001);
                        t += 0.001;
                    }
                    *slot = s.value;
                }
                let worst = got.iter().zip(want).map(|(g, w)| (g - w).abs()).fold(0.0, f32::max);
                out.push((preset, motion, got, worst));
            }
        }
        set_feel(Motion::Snap, false);
        for (preset, motion, got, worst) in &out {
            println!("{preset:?} {motion:?}: {got:.2?} (worst {worst:.3})");
        }
        assert!(out.iter().all(|o| o.3 < 0.03), "against the mockup's table");
    }

    /// A big panel lands without overshoot in every feel, and stands (98% of
    /// the way) in about 120 ms: 130 at most, even in Heavy.
    #[test]
    fn a_panel_lands_without_overshoot_in_every_feel() {
        for motion in [Motion::Snap, Motion::Heavy, Motion::Glide, Motion::Quick] {
            set_feel(motion, false);
            let mut s = super::super::spring::Spring::unit(0.0, PANEL);
            s.to(1.0);
            let (mut t, mut stood) = (0.0f32, None);
            while t < 1.0 {
                s.step(0.001);
                t += 0.001;
                assert!(s.value <= 1.0 + 1e-4, "{motion:?}: {} at {t}", s.value);
                if stood.is_none() && s.value >= 0.98 {
                    stood = Some(t);
                }
            }
            let stood = stood.expect("stands");
            assert!((0.060..=0.130).contains(&stood), "{motion:?}: stands at {stood}");
        }
        set_feel(Motion::Snap, false);
    }

    #[test]
    fn reduced_motion_never_overshoots_whatever_the_theme() {
        for motion in [Motion::Snap, Motion::Heavy, Motion::Glide, Motion::Quick] {
            set_feel(motion, true);
            for preset in [SHAPE, PLATE, PISTON, DETENT] {
                let mut s = super::super::spring::Spring::new(0.0, preset);
                s.to(100.0);
                for _ in 0..600 {
                    s.step(1.0 / 120.0);
                    assert!(s.value <= 100.0 + 0.01, "{preset:?}: {}", s.value);
                }
            }
            assert_eq!(feel().stepped(120.0), 120.0);
        }
    }

    /// The doors fall shut as a Heavy close (p², no steps any more), hold, part
    /// as a Heavy open, and light their edges as they land: in every feel, done
    /// when the light is gone.
    #[test]
    fn doors_shut_as_a_heavy_close_hold_and_part_as_a_heavy_open() {
        use super::super::mass::{Class, LIGHT_CUT_MS, Move};
        for motion in [Motion::Snap, Motion::Heavy, Motion::Glide, Motion::Quick] {
            set_feel(motion, false);
            let (shut, open) = (Move::new(Class::HeavyClose), Move::new(Class::HeavyOpen));
            let hold = feel().real(DOORS_HOLD_MS);
            // Shutting: eased in, as a falling body, not held in steps.
            assert_eq!(doors(0.0).closed, 0.0);
            assert!((doors(shut.ms / 2.0).closed - 0.25).abs() < 1e-4, "{motion:?}");
            assert!(doors(shut.ms * 0.31).closed > doors(shut.ms * 0.3).closed);
            assert!(!doors(shut.ms - 0.1).met && doors(shut.ms).met);
            // Holding, shut.
            assert_eq!(doors(shut.ms + hold / 2.0).closed, 1.0);
            // Parting as a Heavy open, clear exactly on its time.
            let part = |t: f32| doors(shut.ms + hold + t);
            assert!((part(open.ms / 2.0).closed - (1.0 - open.at(open.ms / 2.0))).abs() < 1e-6);
            assert_eq!(part(open.ms + 0.01).closed, 0.0);
            // The impact's light at the edges: none before it lands, all of
            // the flash as it does, gone by the light's cut.
            assert_eq!(part(open.ms - 1.0).flash, 0.0);
            assert!(part(open.ms + 0.01).flash >= 0.99, "{motion:?}");
            assert_eq!(part(open.ms + LIGHT_CUT_MS + 0.01).flash, 0.0);
            assert!(!part(open.ms + 0.01).done && part(open.ms + LIGHT_CUT_MS + 0.01).done);
        }
        set_feel(Motion::Snap, false);
    }

    /// Whatever runs on a clock runs on the feel's time, as springs do, so a
    /// quick or heavy theme reaches it too. A line that keeps real time on
    /// purpose says so: `// real time:` and why (only Run).
    #[test]
    fn timed_parts_run_on_the_feels_time() {
        for (file, text) in [("dock.rs", include_str!("dock.rs")), ("drive.rs", include_str!("drive.rs")), ("panel.rs", include_str!("panel.rs")), ("scene.rs", include_str!("scene.rs")), ("scene/dashboard.rs", include_str!("scene/dashboard.rs")), ("scene/bubble.rs", include_str!("scene/bubble.rs")), ("scene/states.rs", include_str!("scene/states.rs")), ("gfx.rs", include_str!("gfx.rs")), ("start/mod.rs", include_str!("start/mod.rs")), ("start/parts.rs", include_str!("start/parts.rs")), ("start/body.rs", include_str!("start/body.rs")), ("start/style/mod.rs", include_str!("start/style/mod.rs")), ("start/style/deck.rs", include_str!("start/style/deck.rs")), ("unit.rs", include_str!("unit.rs")), ("stack.rs", include_str!("stack.rs")), ("switcher.rs", include_str!("switcher.rs"))] {
            // The wheels and the switchers keep no clock of their own at all:
            // any time read there is the feel's, or a mass move's.
            let strict = ["unit.rs", "stack.rs", "switcher.rs"].contains(&file);
            for (n, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or_default();
                let real = line.contains("// real time: Run") || line.contains("// real time: the put-away") || line.contains("// real time: a mass move") || line.contains("// real time: a countdown");
                assert!(!code.contains("as_secs_f32() * 1000.0") || code.contains("feel()") || real, "{file}:{}: {line}", n + 1);
                let read = code.contains("as_secs_f32()") || code.contains("as_millis()");
                assert!(!strict || !read || code.contains("feel()") || real, "{file}:{}: {line}", n + 1);
            }
        }
    }

    /// A spring's numbers belong in the table, and so does a press's flash.
    #[test]
    fn nothing_else_writes_its_own_spring() {
        for (file, text) in [("dock.rs", include_str!("dock.rs")), ("drive.rs", include_str!("drive.rs")), ("panel.rs", include_str!("panel.rs")), ("scene.rs", include_str!("scene.rs")), ("scene/dashboard.rs", include_str!("scene/dashboard.rs")), ("scene/bubble.rs", include_str!("scene/bubble.rs")), ("stack.rs", include_str!("stack.rs")), ("switcher.rs", include_str!("switcher.rs")), ("unit.rs", include_str!("unit.rs")), ("start/mod.rs", include_str!("start/mod.rs")), ("start/parts.rs", include_str!("start/parts.rs")), ("start/body.rs", include_str!("start/body.rs")), ("start/style/mod.rs", include_str!("start/style/mod.rs")), ("start/style/deck.rs", include_str!("start/style/deck.rs"))] {
            for (n, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or_default();
                assert!(!(code.contains("Spring::") && code.contains(", (")), "{file}:{}: {line}", n + 1);
                assert!(!["PISTON: (", "DETENT: (", "HOVER: (", "ARRIVE: ("].iter().any(|own| code.contains(own)), "{file}:{}: {line}", n + 1);
            }
        }
    }
}
