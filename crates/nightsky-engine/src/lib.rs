//! The brain of Project Night Sky, free of any Windows code so every rule is unit-tested:
//! the five contexts and the one grammar of controls they share, intents and
//! the app entries that say how each app does them, wheels, adjusters and
//! knob acceleration.
//!
//! The daemon feeds it dial input with millisecond timestamps and the window
//! in front; it answers with [`Effect`]s to carry out and the next time it
//! needs a [`Engine::tick`].

#![forbid(unsafe_code)]

mod action;
pub mod codes;
mod config;
pub mod daily_config;
pub mod desk_config;
mod engine;
pub mod glass;
mod key_place;
pub mod keys;
mod label;
pub mod lock_config;
pub mod mods;
pub mod windhawk;
pub mod sheet;
mod typing;
pub mod vibe_config;
pub mod wall_config;

pub use action::{MOST_AWAKE_MINUTES, MOST_COUNTDOWN_MINUTES, Action, AudioTarget, AwakeOp, ClockOp, DeskTo, DesktopOp, MediaOp, OverlayOp, SwitchOp, SystemOp, WallOp, WidgetsOp, WindowOp};
pub use config::{
    Aim, Along, App, Appearance, AudioSettings, Binding, Config, Context, Controls, DEFAULTS, DockCurve, DockGroup, DockHide, DockMiddle, DockSettings, DockSmoothing, STARTER, GoveeSettings, Integrations, IslandSettings, Item, KeyId, Knob, LaunchSettings, Launcher, Layout, ModEntry,
    CloseEffect, MinimizeEffect, Motion, MotionSettings, ObsSettings, PanelsSettings, Player, QuickLookSettings, Settings, StartButton, StartSections, StartSettings, SwitchBackground, SwitchDesktops, SwitcherSettings, Target, WEB_ADDRESS, WallpaperSettings, Wheel, When, EFFECT_MS, EFFECT_MS_MAX, EFFECT_MS_MIN,
};
pub use glass::{GlassRule, GlassSettings};
pub use engine::{Effect, Engine, Focus, Hand, ListEntry, Place, Resolved, TurnKind, WheelItem, WheelView};
pub use label::{describe, describe_turn};
pub use typing::{BarKind, Memory as TypingMemory, TypingView};
