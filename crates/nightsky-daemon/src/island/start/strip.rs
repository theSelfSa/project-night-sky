//! The dial strip: what the dial does to the item the highlight is on, at the
//! foot of the centre in every style. It reads Turn, Press and Menu for that
//! item, and a value's live reading while it's held ("TURN · volume 46"). It
//! replaces the static legend. One core part, drawn the same way everywhere;
//! each style says where it stands.

use nightsky_search::Kind;
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_LEADING;

use super::super::gfx::Gfx;
use super::body::View;
use super::data::SideAct;
use super::input::{Group, Spot};
use super::menu;
use super::place::Rect;
use super::style::{Layout, Type, fit, words};

/// The strip's height (DIPs): a key over what it does.
pub(crate) const STRIP_H: f32 = 44.0;

/// What each of the dial's keys does to the item the highlight is on now:
/// the key, then what it does. `lay` says where the pins start.
pub(crate) fn said(view: &View, lay: &Layout) -> Vec<(&'static str, String)> {
    // The menu, while it's open, has the dial.
    if let Some(m) = &view.menu {
        let line = m.lines.get(m.at).map_or(String::new(), |l| short(l));
        return vec![("TURN", "choose".into()), ("PRESS", line), ("BACK", "close".into())];
    }
    let spot = view.spot;
    let d = &view.side.data;
    let pins_from = lay.spots.iter().filter(|(s, _)| s.group == Group::Centre).count().saturating_sub(lay.pins);
    let menu_says = |spot: Spot| menu::lines(view, spot, pins_from, lay.pins).get(1).map(|(l, _)| short(l));
    let with_menu = |mut out: Vec<(&'static str, String)>| {
        out.extend(menu_says(spot).map(|l| ("MENU", l)));
        out
    };
    let mover = ("TURN", "move".to_string());
    match spot.group {
        Group::Centre if lay.pins > 0 && spot.at >= pins_from => match d.pins.get(spot.at - pins_from) {
            Some(p) => with_menu(vec![mover, ("PRESS", format!("open {}", p.name))]),
            None => vec![mover],
        },
        Group::Centre => match view.rows.get(spot.at) {
            Some(row) => {
                let verb = match row.kind {
                    Kind::Web => "search".to_string(),
                    _ => row.verb().to_lowercase(),
                };
                let what = if row.kind == Kind::Web { row.subtitle.clone() } else { row.title.clone() };
                with_menu(vec![mover, ("PRESS", format!("{verb} {what}").trim().to_string())])
            }
            None => vec![mover, ("TYPE", "to search".into())],
        },
        Group::Now | Group::Around => {
            let acts = if spot.group == Group::Now { d.now_actions() } else { d.around_actions() };
            let Some((label, act)) = acts.into_iter().nth(spot.at) else { return vec![mover] };
            match act {
                SideAct::Volume(_) => {
                    let level = d.sound.as_ref().map_or(0, |s| s.percent);
                    if view.locked {
                        vec![("TURN", format!("volume {level}")), ("PRESS", "done".into())]
                    } else {
                        with_menu(vec![mover, ("PRESS", format!("set volume · {level}"))])
                    }
                }
                SideAct::StartFocus(_) => {
                    let m = view.focus_minutes();
                    if view.locked {
                        vec![("TURN", format!("focus {m} min")), ("PRESS", format!("start {m} min"))]
                    } else {
                        with_menu(vec![mover, ("PRESS", format!("set focus · {m} min"))])
                    }
                }
                SideAct::Desktop(_) => with_menu(vec![mover, ("PRESS", format!("go to {label}"))]),
                SideAct::Note(_) => with_menu(vec![mover, ("PRESS", format!("open {label}"))]),
                SideAct::Output(_) => {
                    let out = d.sound.as_ref().map_or(String::new(), |s| s.output.clone());
                    if view.locked {
                        vec![("TURN", format!("output {out}")), ("PRESS", "done".into())]
                    } else {
                        with_menu(vec![mover, ("PRESS", format!("set output · {out}"))])
                    }
                }
                SideAct::StartTimer(m) => with_menu(vec![mover, ("PRESS", format!("start a {m} min timer"))]),
                SideAct::Stopwatch => with_menu(vec![mover, ("PRESS", "start the stopwatch".into())]),
                SideAct::File(_) => with_menu(vec![mover, ("PRESS", format!("open {label}"))]),
                SideAct::Power => with_menu(vec![mover, ("PRESS", "power settings".into())]),
                SideAct::Wifi => with_menu(vec![mover, ("PRESS", "Wi-Fi settings".into())]),
                SideAct::Dial => with_menu(vec![mover, ("PRESS", "dial settings".into())]),
                SideAct::Clip(_) => with_menu(vec![mover, ("PRESS", "copy it again".into())]),
                SideAct::OpenDownloads => with_menu(vec![mover, ("PRESS", "open Downloads".into())]),
                SideAct::SoundSettings => with_menu(vec![mover, ("PRESS", "sound settings".into())]),
                SideAct::Devices => with_menu(vec![mover, ("PRESS", "Bluetooth & devices".into())]),
                SideAct::Pair(name, _) => vec![mover, ("PRESS", format!("disconnect {name}"))],
                _ => with_menu(vec![mover, ("PRESS", lower_first(&label))]),
            }
        }
    }
}

/// A menu line as the strip says it: lower case, the long ones shorter.
fn short(line: &str) -> String {
    match line {
        "Run as administrator" => "run as admin".into(),
        "Open file location" => "open its folder".into(),
        _ => lower_first(line),
    }
}

/// "Pause" as "pause"; a name ("Join Stand-up") keeps its capitals after
/// the first word.
fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
}

/// Draws the strip in `r`: a rule over it, then each key over what it does,
/// the keys sharing its width.
pub(crate) fn draw(g: &Gfx, r: Rect, said: &[(&'static str, String)]) {
    let tk = &g.theme;
    g.line((r.x, r.y + 0.5), (r.right(), r.y + 0.5), tk.line_strong, 1.0, 1.0);
    if said.is_empty() {
        return;
    }
    // PRESS, saying the most, gets the most room.
    let weight = |k: &str| if k == "PRESS" { 2.0 } else { 1.0 };
    let total: f32 = said.iter().map(|(k, _)| weight(k)).sum();
    let key = Type::mono(12.0).spaced(0.12);
    let does = Type::ui(13.0);
    let mut x = r.x;
    for (name, what) in said {
        let cw = (r.w * weight(name) / total).floor();
        words(g, name, key, Rect::new(x, r.y + 7.0, cw - 8.0, 17.0), tk.accent, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        words(g, &fit(g, what, does, cw - 8.0), does, Rect::new(x, r.y + 24.0, cw - 8.0, 18.0), tk.ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        x += cw;
    }
}

/// What the strip says in one line: two hints at most. PRESS and MENU (or BACK,
/// with the menu open); while a value is held, TURN with its reading and PRESS.
pub(crate) fn two(said: &[(&'static str, String)]) -> Vec<(&'static str, String)> {
    let held = said.first().is_some_and(|(k, w)| *k == "TURN" && w != "move" && w != "choose");
    let out: Vec<(&'static str, String)> = if held { said.iter().take(2).cloned().collect() } else { said.iter().filter(|(k, _)| *k != "TURN").take(2).cloned().collect() };
    if out.is_empty() { said.iter().take(1).cloned().collect() } else { out }
}

/// Draws the strip in one line in `r`, where a short screen's result count
/// stood: each key in the accent before what it does, each with room for its
/// words, shared out by how long they are where they don't all fit.
pub(crate) fn draw_line(g: &Gfx, r: Rect, said: &[(&'static str, String)]) {
    let tk = &g.theme;
    let key = Type::mono(12.0).spaced(0.12);
    let does = Type::ui(13.0);
    let want = |(k, w): &(&'static str, String)| super::style::width(g, k, key) + 6.0 + super::style::width(g, w, does) + 12.0;
    // Where both don't fit whole, the first alone (PRESS, or TURN with
    // what it's set to): one said whole over two cut short.
    let mut shown = two(said);
    if shown.len() > 1 && shown.iter().map(want).sum::<f32>() > r.w {
        shown.truncate(1);
    }
    let wants: Vec<f32> = shown.iter().map(want).collect();
    let sum: f32 = wants.iter().sum();
    let mut x = r.x;
    for ((name, what), want) in shown.iter().zip(&wants) {
        let cw = if sum <= r.w { want + (r.w - sum) / wants.len() as f32 } else { r.w * want / sum }.floor();
        let kw = super::style::width(g, name, key) + 6.0;
        words(g, name, key, Rect::new(x, r.y, kw, r.h), tk.accent, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        let room = (cw - kw - 8.0).max(0.0);
        words(g, &fit(g, what, does, room), does, Rect::new(x + kw, r.y, room, r.h), tk.ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        x += cw;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::island::start::data::{FOCUS_FIRST, Side, sample_data, sample_rows};
    use crate::island::start::menu::MenuView;
    use crate::island::start::style;
    use nightsky_theme::StartStyle;

    // The dial strip names the selected item's actions: a result's press and
    // its menu, a pin's, a side item's, a value's reading while it's held, and
    // the menu's own line while that's open.
    #[test]
    fn the_dial_strip_names_the_selected_items_actions() {
        let mut side = Side::default();
        side.take(sample_data());
        let view = View { line: "ter".into(), rows: sample_rows(), side, ..View::default() };
        let b = crate::island::start::place::sheet_box(Rect::new(0.0, 0.0, 1920.0, 1080.0), 1.0, None, nightsky_theme::Form::Clamp);
        let lay = style::of(StartStyle::Deck).layout(&b, &view);
        let say = |view: &View| said(view, &lay).into_iter().map(|(k, w)| format!("{k} · {w}")).collect::<Vec<_>>().join("   ");
        assert_eq!(say(&view), "TURN · move   PRESS · open Windows Terminal   MENU · run as admin");
        let at = |group, at| View { spot: Spot { group, at }, ..view.clone() };
        assert_eq!(say(&at(Group::Centre, 4)), "TURN · move   PRESS · search Bing");
        let d = view.side.data.clone();
        let now = |act: &SideAct| at(Group::Now, d.now_at(act).unwrap());
        assert_eq!(say(&now(&SideAct::Desktop(2))), "TURN · move   PRESS · go to Play   MENU · close desktop");
        let volume = now(&SideAct::Volume(0));
        assert_eq!(say(&volume), "TURN · move   PRESS · set volume · 42   MENU · next output");
        assert_eq!(say(&View { locked: true, ..volume.clone() }), "TURN · volume 42   PRESS · done", "held, the live value");
        assert_eq!(say(&at(Group::Around, 1)), "TURN · move   PRESS · open Discord   MENU · clear");
        // A focus to start, held and turned.
        let mut quiet = sample_data();
        quiet.timers.retain(|t| t.id != "clock:focus");
        let mut side = Side::default();
        side.take(quiet);
        let focus_at = side.data.now_at(&SideAct::StartFocus(FOCUS_FIRST)).unwrap();
        let focus = View { side, spot: Spot { group: Group::Now, at: focus_at }, locked: true, focus_set: 35, ..view.clone() };
        assert_eq!(say(&focus), "TURN · focus 35 min   PRESS · start 35 min");
        // The menu open: it has the dial.
        let open = View { menu: Some(MenuView { spot: Spot::default(), lines: vec!["Open".into(), "Run as administrator".into()], at: 1 }), ..view.clone() };
        assert_eq!(say(&open), "TURN · choose   PRESS · run as admin   BACK · close");
        // Nothing found yet: the line takes what's typed.
        assert_eq!(say(&View { rows: Vec::new(), ..view.clone() }), "TURN · move   TYPE · to search");
    }
}
