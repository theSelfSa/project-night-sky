//! The wallpaper switcher's vocabulary and the right-click menu's: the
//! transitions, picker styles and forms a theme can bring. Kept in one place so the theme format can move them.
//! What each one draws is the daemon's business; every transition named
//! here has its own shader there (a name it doesn't know is a theme error).

macro_rules! names {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $id:literal, $label:literal;)* }) => {
        names! { $(#[$doc])* $name { $($variant = $id, $label;)* } old {} }
    };
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $id:literal, $label:literal;)* } old { $($old:literal => $to:ident;)* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum $name {
            #[default]
            $($variant,)*
        }

        impl $name {
            /// Every one, in the order they are offered.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            pub fn parse(text: &str) -> Option<Self> {
                match text.trim() {
                    $($id => Some(Self::$variant),)*
                    // Names from before, still read.
                    $($old => Some(Self::$to),)*
                    _ => None,
                }
            }

            /// As a theme writes it.
            pub fn id(self) -> &'static str {
                match self {
                    $(Self::$variant => $id,)*
                }
            }

            /// As people read it.
            pub fn label(self) -> &'static str {
                match self {
                    $(Self::$variant => $label,)*
                }
            }

            /// Every id, for messages.
            pub fn ids() -> String {
                Self::ALL.iter().map(|s| s.id()).collect::<Vec<_>>().join(", ")
            }
        }
    };
}

names! {
    /// How one wallpaper gives way to the next.
    WallTransition {
        Fade = "fade", "Fade";
        Dip = "dip", "Dip";
        SoftWipe = "soft-wipe", "Soft wipe";
        Iris = "iris", "Iris";
        FormIris = "form-iris", "Form iris";
        ClockSweep = "clock-sweep", "Clock sweep";
        Blinds = "blinds", "Blinds";
        CheckerWave = "checker-wave", "Checker wave";
        Develop = "develop", "Develop";
        NoiseDissolve = "noise-dissolve", "Noise dissolve";
        Halftone = "halftone", "Halftone";
        Dither = "dither", "Dither";
        Hive = "hive", "Hive";
        BlastDoors = "blast-doors", "Blast doors";
        Aperture = "aperture", "Aperture";
        InkBleed = "ink-bleed", "Ink bleed";
        Brush = "brush", "Brush";
        Hanko = "hanko", "Hanko";
        GlitchTear = "glitch-tear", "Glitch tear";
        Pixelate = "pixelate", "Pixelate";
        Crt = "crt", "CRT";
        Cube = "cube", "Cube";
        Slash = "slash", "Slash";
        Push = "push", "Push";
        ZoomThrough = "zoom-through", "Zoom-through";
        Rebuild = "rebuild", "Rebuild";
        ImpactFrames = "impact-frames", "Impact frames";
        Dust = "dust", "Dust";
        Burn = "burn", "Burn";
        Hyperspace = "hyperspace", "Hyperspace";
        GravityLens = "gravity-lens", "Gravity lens";
        Datamosh = "datamosh", "Datamosh";
        Ripple = "ripple", "Ripple";
        Freeze = "freeze", "Freeze";
        WhipPan = "whip-pan", "Whip pan";
        Warp = "warp", "Warp";
        Breathe = "breathe", "Breathe";
        SpeedLines = "speed-lines", "Anime speed-lines";
    }
}

names! {
    /// How the wallpaper picker lays out its cards.
    WallPicker {
        Strip = "strip", "Strip";
        Slant = "slant", "Slant";
        Fan = "fan", "Fan";
        Cards = "cards", "Cards";
        Deck = "deck", "Deck";
        Coverflow = "coverflow", "Coverflow";
        Flow = "flow", "Flow";
        Hexagons = "hexagons", "Hexagons";
        Orbit = "orbit", "Orbit";
        Fisheye = "fisheye", "Fisheye";
        Tunnel = "tunnel", "Tunnel";
        RadialFan = "radial-fan", "Radial fan";
    }
    old {
        "hangar" => Coverflow;
        "drum" => Coverflow;
        "byobu" => Cards;
        "split-flap" => Strip;
        "timeline" => Strip;
        "screens" => Strip;
        "magazine" => Fisheye;
        "contact-sheet" => Fisheye;
        "mosaic" => Fisheye;
        "dial-ring" => Orbit;
        "colour-wheel" => Orbit;
        "spiral" => Orbit;
        "liquid" => Slant;
        "hive" => Hexagons;
    }
}

names! {
    /// What the right-click menu's crescent is made of. Every option keeps its
    /// place in all of them.
    MenuForm {
        Blades = "blades", "Blades";
        Ink = "ink", "Ink";
        Wings = "wings", "Wings";
        Trails = "trails", "Trails";
        Field = "field", "Field";
        Reactor = "reactor", "Reactor";
        Scope = "scope", "Scope";
        Console = "console", "Console";
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_are_unique() {
        for t in WallTransition::ALL {
            assert_eq!(WallTransition::parse(t.id()), Some(*t));
            assert_eq!(WallTransition::ALL.iter().filter(|o| o.id() == t.id()).count(), 1);
        }
        for p in WallPicker::ALL {
            assert_eq!(WallPicker::parse(p.id()), Some(*p));
            assert_eq!(WallPicker::ALL.iter().filter(|o| o.id() == p.id()).count(), 1);
        }
        assert_eq!(WallTransition::default(), WallTransition::Fade);
        assert_eq!(WallPicker::default(), WallPicker::Strip);
        assert!(WallTransition::parse("nope").is_none());
    }

    #[test]
    fn the_older_picker_names_still_read() {
        for (old, now) in [("hangar", WallPicker::Coverflow), ("byobu", WallPicker::Cards), ("split-flap", WallPicker::Strip), ("dial-ring", WallPicker::Orbit), ("liquid", WallPicker::Slant), ("hive", WallPicker::Hexagons), ("mosaic", WallPicker::Fisheye)] {
            assert_eq!(WallPicker::parse(old), Some(now), "{old}");
        }
        assert_eq!(WallPicker::ALL.len(), 12);
        assert!(WallPicker::ids().split(", ").all(|id| id != "hangar"), "old names aren't offered");
    }
}
