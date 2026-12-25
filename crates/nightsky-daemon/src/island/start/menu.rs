//! Start's menu: what Menu does to the item the highlight is on. The same in
//! every style: a small card of its lines by the item, drawn by the core over
//! the sheet with the main tier's kit standing forward, on the theme's own
//! face.
//!
//! - **A result:** open it, run it as administrator, open the folder it's in,
//!   copy its path, put it on the dock, as its kind allows.
//! - **A pin:** open it, or as administrator.
//! - **A side item:** its other actions: an activity's buttons, a desktop's
//!   close, a notice's clear, the sound's mute and outputs, a link copied,
//!   a timer instead of a focus.
//!
//! The dial turns through the lines, a press runs one; Back, Menu again or a
//! click off the card closes it.

use nightsky_search::Kind;
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_LEADING;

use super::super::gfx::{Gfx, rect};
use super::super::{DeskAsk, DockCommand, MediaCommand};
use super::body::{View, box_key};
use super::data::{SideAct, Sent, StartCommand, StartData};
use super::input::{Group, Spot};
use super::module::{Stance, Tier};
use super::parts::{PartId, Parts, key_of};
use super::place::{Rect, SheetBox};
use super::style::{Type, fit, words};

/// The menu as the sheet shows it: the item it's for, its lines, and the
/// one lit.
#[derive(Clone, Debug, Default, Hash, PartialEq, Eq)]
pub(crate) struct MenuView {
    pub spot: Spot,
    pub lines: Vec<String>,
    pub at: usize,
}

/// What a line does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Does {
    /// Runs the result as a press does, as administrator with `admin`.
    Run { admin: bool },
    /// Sends this, as a side item's action does.
    Send(Sent),
}

/// The most lines a menu has (three to five).
pub(crate) const MOST: usize = 5;
/// A line's height, the card's width and its padding (DIPs).
const LINE_H: f32 = 30.0;
const WIDE: f32 = 236.0;
const PAD: f32 = 6.0;
const FACE: Type = Type::ui(14.0);

/// The lines of the menu for `spot`: what's found and the pins in the
/// centre (the pins from `pins_from`), else the side item there.
pub(crate) fn lines(view: &View, spot: Spot, pins_from: usize, pins: usize) -> Vec<(String, Does)> {
    let d = &view.side.data;
    let send = |label: &str, sent: Sent| (label.to_string(), Does::Send(sent));
    let start = |label: &str, c: StartCommand| send(label, Sent::Start(c));
    let mut out = match spot.group {
        Group::Centre if pins > 0 && spot.at >= pins_from => match d.pins.get(spot.at - pins_from) {
            Some(pin) => vec![start("Open", StartCommand::Pin(pin.key.clone())), start("Run as administrator", StartCommand::PinAdmin(pin.key.clone()))],
            None => Vec::new(),
        },
        Group::Centre => match view.rows.get(spot.at) {
            Some(row) => {
                let (line, at) = (view.line.clone(), spot.at);
                let mut out = vec![(row.verb().to_string(), Does::Run { admin: false })];
                let folder = || start("Open file location", StartCommand::Folder { line: line.clone(), row: at });
                let path = || start("Copy path", StartCommand::CopyPath { line: line.clone(), row: at });
                let files = |label: &str, inside: bool| start(label, StartCommand::InFiles { line: line.clone(), row: at, inside });
                match row.kind {
                    Kind::App => {
                        out.push(("Run as administrator".into(), Does::Run { admin: true }));
                        out.extend([folder(), path(), start("Pin to dock", StartCommand::PinRow { line: line.clone(), row: at })]);
                    }
                    Kind::File => {
                        out.push(("Run as administrator".into(), Does::Run { admin: true }));
                        out.extend([folder(), files("Show in Night Sky Files", false), path()]);
                    }
                    Kind::Folder => out.extend([files("Open in Night Sky Files", true), path()]),
                    _ => {}
                }
                out
            }
            None => Vec::new(),
        },
        Group::Now => d.now_actions().into_iter().nth(spot.at).map(|(_, act)| side(d, &act, view.focus_minutes())).unwrap_or_default(),
        Group::Around => d.around_actions().into_iter().nth(spot.at).map(|(_, act)| side(d, &act, view.focus_minutes())).unwrap_or_default(),
    };
    out.truncate(MOST);
    out
}

/// A side item's lines: everything it can do, its own action first; a
/// focus to start, for `focus` minutes as turned.
fn side(d: &StartData, act: &SideAct, focus: u16) -> Vec<(String, Does)> {
    let send = |label: &str, sent: Sent| (label.to_string(), Does::Send(sent));
    let start = |label: &str, c: StartCommand| send(label, Sent::Start(c));
    let dock = |label: &str, c: DockCommand| send(label, Sent::Dock(c));
    // What a side item itself sends, as a line.
    let does = |label: &str, a: SideAct| a.sent().map(|sent| send(label, sent));
    let muted = d.sound.as_ref().is_some_and(|s| s.muted);
    let lines = |all: Vec<Option<(String, Does)>>| all.into_iter().flatten().collect::<Vec<_>>();
    match act {
        SideAct::Activity(id, _) => {
            let all = d.needs.iter().chain(&d.timers).chain(&d.running);
            all.filter(|a| a.id == *id).flat_map(|a| a.actions.iter().enumerate().map(|(i, (label, _))| dock(label, DockCommand::Act(id.clone(), i)))).collect()
        }
        SideAct::Media(_) => {
            let playing = d.playing.as_ref().is_some_and(|p| p.playing);
            vec![send(if playing { "Pause" } else { "Play" }, Sent::Media(MediaCommand::Toggle)), send("Next", Sent::Media(MediaCommand::Next)), send("Previous", Sent::Media(MediaCommand::Previous))]
        }
        SideAct::Desktop(id) => lines(vec![does("Go", act.clone()), Some(dock("Close desktop", DockCommand::Desk(DeskAsk::Close(*id))))]),
        SideAct::NewDesktop => lines(vec![does("New desktop", SideAct::NewDesktop)]),
        SideAct::Note(id) => lines(vec![does("Open", act.clone()), Some(dock("Clear", DockCommand::Dismiss(Some(*id))))]),
        SideAct::Join(link) => lines(vec![does("Join", act.clone()), Some(start("Copy link", StartCommand::Copy(link.clone())))]),
        SideAct::Volume(_) | SideAct::Mute | SideAct::Output(_) => {
            lines(vec![does(if muted { "Unmute" } else { "Mute" }, SideAct::Mute), does("Next output", SideAct::Output(true)), does("Output before", SideAct::Output(false))])
        }
        SideAct::StartFocus(_) => lines(vec![
            does(&format!("Start focus · {focus} min"), SideAct::StartFocus(focus)),
            does("Timer · 5 min", SideAct::StartTimer(5)),
            does("Timer · 10 min", SideAct::StartTimer(10)),
            does("Timer · 15 min", SideAct::StartTimer(15)),
        ]),
        SideAct::FocusMinutes(_) | SideAct::StartTimer(_) => Vec::new(),
        SideAct::Pair(..) => lines(vec![does("Disconnect", act.clone())]),
        SideAct::Resume => lines(vec![does(&format!("Resume {}", d.last_player.as_ref().map_or("the player", |l| l.app.as_str())), SideAct::Resume)]),
        SideAct::Stopwatch => lines(vec![does("Start the stopwatch", SideAct::Stopwatch)]),
        SideAct::File(path) => lines(vec![does("Open", act.clone()), Some(start("Open file location", StartCommand::ShowFile(path.clone()))), Some(start("Show in Night Sky Files", StartCommand::ShowInFiles(path.clone()))), Some(start("Copy path", StartCommand::FilePath(path.clone())))]),
        SideAct::LinkCalendar => lines(vec![does("Link a calendar", SideAct::LinkCalendar), Some(start("Don't show again", StartCommand::CalendarHintOff))]),
        SideAct::Power => lines(vec![does("Power settings", SideAct::Power)]),
        SideAct::Wifi => lines(vec![does("Wi-Fi settings", SideAct::Wifi)]),
        SideAct::Dial => lines(vec![does("Dial settings", SideAct::Dial)]),
        SideAct::OpenDownloads => lines(vec![does("Open Downloads", SideAct::OpenDownloads)]),
        SideAct::SoundSettings => lines(vec![does("Sound settings", SideAct::SoundSettings)]),
        SideAct::Devices => lines(vec![does("Bluetooth & devices", SideAct::Devices)]),
        SideAct::Clip(id) => {
            let pinned = d.clips.iter().any(|c| c.id == *id && c.pinned);
            lines(vec![does("Copy", act.clone()), Some(start("Paste into the window in front", StartCommand::ClipPaste(id.clone()))), Some(start(if pinned { "Unpin" } else { "Pin" }, StartCommand::ClipPin(id.clone())))])
        }
    }
}

/// Where the card stands for `n` lines by `item` on a sheet `sheet` across
/// and down (DIPs): beside the item, on the side with room (its right
/// first), its top level with the item's and kept on the sheet; and each
/// line in it.
pub(crate) fn place(n: usize, item: Rect, sheet: (f32, f32)) -> (Rect, Vec<Rect>) {
    let w = WIDE.min(sheet.0 - 16.0);
    let h = n as f32 * LINE_H + 2.0 * PAD;
    let x = if item.right() + 8.0 + w <= sheet.0 - 8.0 {
        item.right() + 8.0
    } else if item.x - 8.0 - w >= 8.0 {
        item.x - 8.0 - w
    } else {
        // No room either side (a wide row): over its right end.
        (item.right() - w).clamp(8.0, (sheet.0 - 8.0 - w).max(8.0))
    };
    let y = item.y.min(sheet.1 - 8.0 - h).max(8.0);
    let card = Rect::new(x.round(), y.round(), w, h);
    let rows = (0..n).map(|k| Rect::new(card.x + PAD, card.y + PAD + k as f32 * LINE_H, card.w - 2.0 * PAD, LINE_H)).collect();
    (card, rows)
}

/// Draws the menu, if one is open, as a part of its own over everything
/// on the sheet; else takes it away. True when it was drawn.
pub(crate) fn draw(parts: &mut Parts, g: &Gfx, b: &SheetBox, view: &View, item: Option<Rect>) -> bool {
    // Not set this round, the part is gone at its end.
    let (Some(m), Some(item)) = (&view.menu, item) else { return false };
    let (card, rows) = place(m.lines.len(), item, (b.sheet.w, b.sheet.h));
    // The shadow falls inside the part's box: it's drawn a little larger.
    let at = Rect::new(card.x - 4.0, card.y - 4.0, card.w + 16.0, card.h + 18.0);
    let k = box_key(g, b);
    parts.set(g, PartId::Menu, at, key_of(&(k, m)), |g| {
        let tk = &g.theme;
        let kit = super::tier::kit(tk, Tier::Main, Stance::Forward);
        let shadow = Rect::new(card.x + 3.0, card.y + 6.0, card.w, card.h);
        g.fill_round(rect(shadow.x, shadow.y, shadow.w, shadow.h), 4.0, kit.shadow.rgb, 0.35 * kit.shadow.alpha.min(1.0));
        g.fill_round(rect(card.x, card.y, card.w, card.h), 4.0, tk.screen, 0.97);
        g.stroke_round(rect(card.x + 0.5, card.y + 0.5, card.w - 1.0, card.h - 1.0), 4.0, kit.rim.1, 1.0, kit.rim.0);
        for (i, (line, r)) in m.lines.iter().zip(&rows).enumerate() {
            let lit = i == m.at;
            if lit {
                g.fill_round(rect(r.x, r.y + 1.0, r.w, r.h - 2.0), 3.0, kit.chip.0, kit.chip.2);
            }
            let ink = if lit { kit.chip.1 } else { tk.ink };
            words(g, &fit(g, line, FACE, r.w - 20.0), FACE, Rect::new(r.x + 10.0, r.y, r.w - 20.0, r.h), ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::island::start::data::{Row, Side, sample_data, sample_rows};

    fn view_with(rows: Vec<Row>) -> View {
        View { line: "ter".into(), rows, side: Side { data: std::sync::Arc::new(sample_data()), turn: 1 }, ..View::default() }
    }

    // Menu on a result offers run as administrator, its folder, its path and
    // the dock, after the result's own verb; a pin opens, or as administrator;
    // and a side item lists all it can do.
    #[test]
    fn menu_on_a_result_offers_admin_folder_copy_path_and_pin() {
        let view = view_with(sample_rows());
        let app = lines(&view, Spot { group: Group::Centre, at: 0 }, 99, 0);
        let said: Vec<&str> = app.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(said, ["Open", "Run as administrator", "Open file location", "Copy path", "Pin to dock"]);
        assert_eq!(app[1].1, Does::Run { admin: true });
        assert_eq!(app[2].1, Does::Send(Sent::Start(StartCommand::Folder { line: "ter".into(), row: 0 })));
        assert_eq!(app[3].1, Does::Send(Sent::Start(StartCommand::CopyPath { line: "ter".into(), row: 0 })));
        assert_eq!(app[4].1, Does::Send(Sent::Start(StartCommand::PinRow { line: "ter".into(), row: 0 })));
        // A file has no dock; a setting only goes.
        let file: Vec<String> = lines(&view, Spot { group: Group::Centre, at: 2 }, 99, 0).into_iter().map(|(l, _)| l).collect();
        assert_eq!(file, ["Open", "Run as administrator", "Open file location", "Show in Night Sky Files", "Copy path"]);
        assert_eq!(lines(&view, Spot { group: Group::Centre, at: 3 }, 99, 0).len(), 1);
        // A pin.
        let pin = lines(&view, Spot { group: Group::Centre, at: 5 }, 5, 8);
        assert_eq!(pin.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(), ["Open", "Run as administrator"]);
        assert_eq!(pin[1].1, Does::Send(Sent::Start(StartCommand::PinAdmin("zen".into()))));
        // Side items: a desktop closes, a notice clears, the volume mutes.
        let d = &view.side.data;
        let at = |act: &SideAct| Spot { group: Group::Now, at: d.now_at(act).unwrap() };
        let desk = lines(&view, at(&SideAct::Desktop(2)), 99, 0);
        assert_eq!(desk[1], ("Close desktop".into(), Does::Send(Sent::Dock(DockCommand::Desk(DeskAsk::Close(2))))));
        let sound = lines(&view, at(&SideAct::Volume(0)), 99, 0);
        assert_eq!(sound.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(), ["Mute", "Next output", "Output before"]);
        let notice = lines(&view, Spot { group: Group::Around, at: 1 }, 99, 0);
        assert_eq!(notice[1], ("Clear".into(), Does::Send(Sent::Dock(DockCommand::Dismiss(Some(1))))));
        // Never more than five lines, and the card stays on the sheet.
        for spot in [Spot { group: Group::Centre, at: 0 }, at(&SideAct::Volume(0))] {
            assert!(lines(&view, spot, 99, 0).len() <= MOST);
        }
        let (card, rows) = place(5, Rect::new(1180.0, 600.0, 50.0, 30.0), (1240.0, 720.0));
        assert!(card.x >= 8.0 && card.right() <= 1232.0 && card.bottom() <= 712.0 && rows.len() == 5, "{card:?}");
    }

    // A clipboard text's menu: copy it again, paste it into the window in
    // front, or pin it (Unpin once it's pinned). Made-up texts.
    #[test]
    fn a_clipboard_text_copies_pastes_or_pins() {
        use crate::island::start::data::Clip;
        let mut d = sample_data();
        d.clips = vec![Clip { id: "sample-1".into(), text: "Made-up copy".into(), pinned: false }];
        let act = SideAct::Clip("sample-1".into());
        let labels = |d: &StartData| side(d, &act, 25).into_iter().map(|(l, _)| l).collect::<Vec<_>>();
        assert_eq!(labels(&d), ["Copy", "Paste into the window in front", "Pin"]);
        let sent: Vec<Does> = side(&d, &act, 25).into_iter().map(|(_, s)| s).collect();
        assert_eq!(sent[1], Does::Send(Sent::Start(StartCommand::ClipPaste("sample-1".into()))));
        assert_eq!(sent[2], Does::Send(Sent::Start(StartCommand::ClipPin("sample-1".into()))));
        d.clips[0].pinned = true;
        assert_eq!(labels(&d)[2], "Unpin");
    }
}
