//! Start's reactions: everything you do answers, and only where something
//! changed.
//!
//! | Event | What answers (Lively) | Calm |
//! | --- | --- | --- |
//! | A module stands forward (the focus comes to it, or a call) | it lifts and grows; leaders to it are drawn in | its rim, chip, haze and shadow change in place |
//! | It settles (the focus leaves, the call ends) | it comes back down | in place |
//! | A key types | the main screen's rim glows; the caret kicks | nothing but the text |
//! | The top hit changes | it's scanned in from the top, from 25% | it changes in place |
//! | A value changes (the clock's seconds) | that value alone lifts in | it changes in place |
//! | A notice comes | a tracer runs | nothing moves |
//!
//! The light of standing forward is drawn into the module's face and shadow
//! (`tier::kit` by stance), so Calm shows it with no cue at all. Its travel
//! is a look that holds while the module stands forward ([`standing`]); a
//! reaction cue only carries it from one stance to the other.

use super::super::motion::{CONTENT, HOVER, PISTON, PLATE, SLIDE};
use super::body::View;
use super::module::{ModId, Module, Stance, stand, stand_as};
use super::parts::{Look, PartId};
use super::place::SheetBox;
use super::rig::{Rig, leader_cues};
use super::style::{Cue, Layout};

/// Something the sheet answers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Event {
    /// A module's stance changed: the focus came or went, a call came or ended.
    Stance { module: ModId, from: Stance, to: Stance },
    /// A key typed into the line.
    Typed,
    /// What's found first changed.
    TopHit,
    /// A part holding a value was drawn again for its new value.
    Value(PartId),
    /// A notice came.
    Notice,
}

/// The modules whose stance differs between `before` and `after`.
pub(crate) fn stance_changes(before: &[(ModId, Stance)], after: &[Module]) -> Vec<Event> {
    after
        .iter()
        .filter_map(|m| {
            let from = before.iter().find(|(id, _)| *id == m.id).map_or(Stance::Rest, |(_, s)| *s);
            (from != m.stance).then_some(Event::Stance { module: m.id, from, to: m.stance })
        })
        .collect()
}

/// The looks that hold while modules stand forward (Lively): each lifted and
/// grown as its stance says, as far as its neighbours leave room
/// ([`stand_as`]), laid over whatever else moves it.
pub(crate) fn standing(mods: &[Module]) -> Vec<(PartId, Look)> {
    stand(mods).into_iter().map(|(m, l)| (PartId::Module(m), l)).collect()
}

/// The shared reactions every style has, unless it answers otherwise.
pub(crate) fn answer(event: &Event, mods: &[Module], rig: &Rig, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
    let _ = (b, view);
    let line_module = mods.iter().find(|m| m.parts.contains(&PartId::Line));
    match *event {
        Event::Stance { module, from, to } => {
            // From where it stood to where it stands: the look held for \`to\` is
            // laid under this, so it starts as \`from\` and lands as \`to\`.
            let (f, t) = (stand_as(mods, module, from), stand_as(mods, module, to));
            let back = Look { dx: f.dx - t.dx, dy: f.dy - t.dy, scale: f.scale / t.scale, ..Look::default() };
            let mut cues = vec![Cue::new(PartId::Module(module), back, Look::default(), HOVER)];
            if to != Stance::Rest {
                // A lit line runs through the gap to it.
                for l in &rig.leaders {
                    cues.extend(leader_cues(l, PLATE, 0.0));
                }
            }
            cues
        }
        Event::Typed => {
            let mut cues = vec![Cue::new(PartId::Caret, Look { scale: 1.8, opacity: 0.6, ..Look::default() }, Look::default(), PISTON)];
            if let Some(m) = line_module.filter(|m| !m.is_whole()) {
                // The rim swells and fades: light, so Calm lands it unseen.
                let glow = PartId::Glow(m.id);
                cues.push(Cue::new(glow, Look::faded(0.0), Look::faded(0.8), SLIDE).light());
                cues.push(Cue::new(glow, Look::default(), Look::faded(0.0), CONTENT).after(120.0).light());
            }
            cues
        }
        Event::TopHit => {
            let h = lay.spots.first().map_or(0.0, |(_, r)| r.h);
            vec![Cue::new(PartId::Results, Look { opacity: 0.25, clip: (0.0, 0.0, 0.0, h), ..Look::default() }, Look::default(), SLIDE)]
        }
        Event::Value(id) => vec![Cue::new(id, Look { dy: 6.0, opacity: 0.0, ..Look::default() }, Look::default(), CONTENT)],
        Event::Notice => rig.tracers.first().map(|r| vec![Cue::new(PartId::Tracer(0), Look::default(), Look::default(), SLIDE).along(*r)]).unwrap_or_default(),
    }
}
