//! What the shortcut sheet lists: the front app's shortcuts, Project Night Sky's own
//! keys as they're set now, and what the dial does in that app.
//!
//! An app's list is `shortcuts.toml` (each from the app's own pages) and then
//! what its App wheel presses, so what the dial does there is found too.

use serde::Deserialize;

use crate::action::{Action, DesktopOp};
use crate::config::{Binding, KeyId, Target};
use crate::engine::{Engine, Resolved};
use crate::keys;
use nightsky_protocol::Control;

/// One line: what it does, and the keys that do it. Each of `keys` is one
/// shortcut, as key names ("Ctrl", "Shift", "T").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub label: String,
    pub keys: Vec<Vec<String>>,
    /// The two are the ends of a row of keys (F1 to F8).
    pub range: bool,
}

/// Lines under one heading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub rows: Vec<Shortcut>,
}

#[derive(Deserialize)]
struct File {
    app: Vec<Listed>,
}

#[derive(Deserialize)]
struct Listed {
    exe: Vec<String>,
    #[cfg(test)]
    source: String,
    keys: Vec<Vec<String>>,
}

/// The lists apps publish, read when a sheet is wanted and not kept.
fn listed() -> Vec<Listed> {
    toml::from_str::<File>(include_str!("../shortcuts.toml")).map(|f| f.app).unwrap_or_default()
}

/// "ctrl+shift+t" as its keys' names.
pub fn caps(combo: &str) -> Option<Vec<String>> {
    Some(keys::parse_combo(combo).ok()?.into_iter().map(keys::display).collect())
}

fn pressed(action: &Action) -> Option<Vec<String>> {
    match action {
        // Media and volume keys are the keyboard's own.
        Action::Keys(k) if !k.iter().any(|k| (0xA6..=0xB7).contains(k)) && !k.is_empty() => Some(k.iter().copied().map(keys::display).collect()),
        _ => None,
    }
}

/// A wheel item that presses keys, as a line.
fn line(r: &Resolved) -> Option<Shortcut> {
    let keys = match &r.target {
        Target::Action(a) => vec![pressed(a)?],
        Target::Turn(left, right) => vec![pressed(left)?, pressed(right)?],
        _ => return None,
    };
    (!r.label.trim().is_empty()).then(|| Shortcut { label: r.label.clone(), keys, range: false })
}

/// Adds a line unless its keys are there already.
fn add(rows: &mut Vec<Shortcut>, new: Shortcut) {
    if !rows.iter().any(|r| r.keys.iter().any(|k| new.keys.contains(k))) {
        rows.push(new);
    }
}

impl Engine {
    /// The shortcuts of the app in front, by its file name; none known, none.
    pub fn app_shortcuts(&self, exe: &str) -> Vec<Shortcut> {
        let mut rows = Vec::new();
        for list in listed().into_iter().filter(|l| l.exe.iter().any(|e| e.eq_ignore_ascii_case(exe))) {
            for row in list.keys {
                if let Some((label, combos)) = row.split_first() {
                    add(&mut rows, Shortcut { label: label.clone(), keys: combos.iter().filter_map(|c| caps(c)).collect(), range: false });
                }
            }
        }
        self.app_wheel_keys().iter().filter_map(line).for_each(|l| add(&mut rows, l));
        rows
    }

    /// Project Night Sky's own keys, as they're set now, by what they're for.
    pub fn own_shortcuts(&self) -> Vec<Group> {
        let mut bound: Vec<_> = self.bindings().into_iter().filter_map(|(name, b)| Some((caps(&name)?, name, b))).collect();
        bound.sort_by(|a, b| a.1.len().cmp(&b.1.len()).then_with(|| a.1.cmp(&b.1)));
        let dial = self.describe(self.context());
        let named = |c: &Control| -> Option<String> {
            let key = |name: &str| dial.iter().find(|(n, _)| n == name).map(|(_, r)| r.clone());
            Some(match c {
                Control::KnobLeft | Control::KnobRight => match key("knob_turn")?.target {
                    Target::Turn(left, right) => crate::describe(if *c == Control::KnobLeft { &left } else { &right }),
                    _ => return None,
                },
                Control::KnobPress => key("knob_click")?.label,
                other => key(KeyId::from_control(*other)?.key())?.label,
            })
        };
        let (mut main, mut desks, mut look) = (Vec::new(), Vec::new(), Vec::new());
        let mut numbered: Vec<(u8, Vec<String>)> = Vec::new();
        for (keys, _, binding) in bound {
            let (label, action) = match &binding {
                Binding::Control(c) => (named(c), None),
                Binding::Item(i) => (Some(i.name()), if let Target::Action(a) = &i.target { Some(a.clone()) } else { None }),
            };
            if let Some(Action::Desktop(DesktopOp::Go(n))) = action {
                numbered.push((n + 1, keys));
                continue;
            }
            let Some(label) = label.filter(|l| !l.is_empty()) else { continue };
            // A wheel opened by name says its title.
            let label = match &binding {
                Binding::Item(i) if i.label.is_none() => match &i.target {
                    Target::Wheel(w) => self.config().wheels.get(w).map_or_else(|| if w == "keys" { "Keys wheel".into() } else { label.clone() }, |w| format!("{} wheel", w.title)),
                    _ => label,
                },
                _ => label,
            };
            // Two that say the same, a knob turned one way and the other, are one line.
            if matches!(binding, Binding::Control(Control::KnobLeft | Control::KnobRight))
                && let Some(row) = main.iter_mut().find(|r: &&mut Shortcut| r.label == label && r.keys.len() == 1)
            {
                row.keys.push(keys);
                continue;
            }
            let row = Shortcut { label, keys: vec![keys], range: false };
            match &binding {
                Binding::Item(i) => match &i.target {
                    Target::Action(Action::Desktop(_)) => desks.push(row),
                    Target::Wheel(w) if w == "desktops" => desks.push(row),
                    Target::Action(Action::Wallpaper(_) | Action::Wall(_) | Action::WallSet(_) | Action::Widgets(_)) => look.push(row),
                    _ => main.push(row),
                },
                Binding::Control(_) => main.push(row),
            }
        }
        numbered.sort();
        // F1 to F8 for desktop 1 to 8 is one line.
        let run = numbered.len() > 2 && numbered.windows(2).all(|w| w[0].0 + 1 == w[1].0 && w[0].1[..w[0].1.len() - 1] == w[1].1[..w[1].1.len() - 1]);
        if let (true, Some(first), Some(last)) = (run, numbered.first(), numbered.last()) {
            let end = last.1.last().cloned().into_iter().collect();
            desks.insert(0, Shortcut { label: format!("Desktop {} to {}", first.0, last.0), keys: vec![first.1.clone(), end], range: true });
        } else {
            desks.extend(numbered.into_iter().map(|(n, keys)| Shortcut { label: format!("Desktop {n}"), keys: vec![keys], range: false }));
        }
        [("Project Night Sky", main), ("Desktops", desks), ("Wallpaper and widgets", look)].into_iter().filter(|(_, r)| !r.is_empty()).map(|(t, rows)| Group { title: t.into(), rows }).collect()
    }

    /// What the dial does with the app in front: its keys, as they're printed
    /// in Settings, and what each does.
    pub fn dial_shortcuts(&self) -> Vec<Shortcut> {
        self.describe(self.context())
            .into_iter()
            .filter(|(_, r)| !r.label.trim().is_empty() && !matches!(r.target, Target::Action(Action::None)))
            .map(|(control, r)| {
                let part = match control.as_str() {
                    "top_left" => "Top left",
                    "top_middle" => "Top middle",
                    "top_right" => "Top right",
                    "side_left_upper" => "Left upper",
                    "side_right_upper" => "Right upper",
                    "side_left_lower" => "Left lower",
                    "side_right_lower" => "Right lower",
                    "knob_turn" => "Turn",
                    "knob_press_turn" => "Press and turn",
                    _ => "Press",
                };
                Shortcut { label: r.label, keys: vec![vec![part.to_string()]], range: false }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, Focus};

    fn engine(exe: &str, own: &str) -> Engine {
        let mut e = Engine::new(Config::parse(own).unwrap());
        e.set_focus(&Focus { window: 1, exe: exe.into(), title: "x".into(), ..Focus::default() });
        e
    }

    fn said(rows: &[Shortcut]) -> Vec<String> {
        rows.iter().map(|r| format!("{}: {}", r.label, r.keys.iter().map(|k| k.join("+")).collect::<Vec<_>>().join(if r.range { " to " } else { " / " }))).collect()
    }

    #[test]
    fn every_listed_key_is_one_and_says_where_it_was_read() {
        let apps = listed();
        assert!(!apps.is_empty(), "the file reads");
        for app in &apps {
            assert!(app.source.starts_with("https://"), "{:?}", app.exe);
            for row in &app.keys {
                assert!(row.len() >= 2 && row[1..].iter().all(|c| caps(c).is_some()), "{row:?}");
            }
            let mut all: Vec<_> = app.keys.iter().flat_map(|r| &r[1..]).collect();
            all.sort();
            let before = all.len();
            all.dedup();
            assert_eq!(all.len(), before, "{:?} lists a key twice", app.exe);
        }
    }

    #[test]
    fn an_apps_list_is_its_own_then_what_its_wheel_presses_each_key_once() {
        let rows = said(&engine("Code.exe", "").app_shortcuts("Code.exe"));
        assert!(rows.contains(&"Commands: Ctrl+Shift+P".to_string()), "{rows:?}");
        assert!(rows.contains(&"Source control: Ctrl+Shift+G".to_string()), "from its wheel: {rows:?}");
        assert!(rows.contains(&"Zoom: Ctrl+- / Ctrl+=".to_string()));
        assert_eq!(rows.iter().filter(|r| r.ends_with(": Ctrl+B")).count(), 1);
        // An app with no list of its own has the keys most apps know.
        let rows = said(&engine("notepad.exe", "").app_shortcuts("notepad.exe"));
        assert!(rows.contains(&"Save: Ctrl+S".to_string()), "{rows:?}");
    }

    #[test]
    fn its_own_keys_are_as_theyre_set_now() {
        let groups = engine("notepad.exe", "").own_shortcuts();
        let all: Vec<String> = groups.iter().flat_map(|g| said(&g.rows)).collect();
        assert_eq!(groups.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(), ["Project Night Sky", "Desktops", "Wallpaper and widgets"]);
        assert!(all.contains(&"System wheel: Ctrl+Alt+Shift+Space".to_string()), "{all:#?}");
        assert!(all.contains(&"Keep awake: Ctrl+Alt+Shift+Y".to_string()));
        assert!(all.contains(&"Volume: Ctrl+Alt+Shift+- / Ctrl+Alt+Shift+=".to_string()), "both ways of the knob on one line");
        assert!(all.iter().all(|r| !r.starts_with(char::is_lowercase)), "every line is in words: {all:#?}");
        assert!(all.contains(&"Desktop 1 to 8: Ctrl+Alt+Shift+F1 to F8".to_string()));
        let own = "[controls.map]\n\"ctrl+alt+shift+y\" = \"none\"\n\"ctrl+shift+f12\" = \"awake:120\"\n\"ctrl+alt+shift+f4\" = \"none\"\n";
        let all: Vec<String> = engine("notepad.exe", own).own_shortcuts().iter().flat_map(|g| said(&g.rows)).collect();
        assert!(all.contains(&"Keep awake 2 h: Ctrl+Shift+F12".to_string()), "{all:#?}");
        assert!(!all.iter().any(|r| r.ends_with("Shift+Y")), "one you freed isn't listed");
        assert!(all.contains(&"Desktop 5: Ctrl+Alt+Shift+F5".to_string()), "a broken row is listed one by one");
    }

    #[test]
    fn the_dials_map_is_for_the_app_in_front() {
        let rows = said(&engine("Code.exe", "").dial_shortcuts());
        assert!(rows.contains(&"Commands: Top middle".to_string()), "{rows:?}");
        assert!(rows.contains(&"System wheel: Left lower".to_string()));
        assert!(rows.iter().any(|r| r.ends_with(": Turn")));
    }
}
