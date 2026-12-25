//! What is kept on disk: each screen's desktop, one for screens of the same
//! shape that have none of their own, and the desktops someone saved.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::board::{Desktop, Kept, MOST};
use crate::kinds::kind;
use crate::options::{Click, Look, Own, tidy};

/// The first with one list of widgets.
pub const VERSION: u32 = 2;
/// As many desktops as can be saved.
pub const SAVED: usize = 60;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    pub desktop: Desktop,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct File {
    pub version: u32,
    /// By screen.
    pub screens: BTreeMap<String, Desktop>,
    /// By shape: `landscape`, `portrait`, `ultrawide`.
    pub shapes: BTreeMap<String, Desktop>,
    pub saved: Vec<Saved>,
}

impl Default for File {
    fn default() -> Self {
        Self { version: VERSION, screens: BTreeMap::new(), shapes: BTreeMap::new(), saved: Vec::new() }
    }
}

pub fn shape_of(w: f32, h: f32) -> &'static str {
    if h > w {
        "portrait"
    } else if w / h.max(1.0) >= 2.0 {
        "ultrawide"
    } else {
        "landscape"
    }
}

/// What a screen gets before anyone chose anything: the time and the date.
pub fn first() -> Desktop {
    let clock = Kept { id: 1, kind: "clock/date".into(), zoom: 1.25, group: Some("g0".into()), ..Kept::default() };
    let group = crate::board::Group { zone: "bl".into(), side: crate::options::Align::Left, level: 'b', behind: false };
    Desktop { items: vec![clock], groups: [("g0".to_string(), group)].into(), ..Desktop::default() }
}

impl File {
    /// The screen's desktop: its own, else what a screen of its shape last
    /// had, else any other's, else the first.
    pub fn of(&self, screen: &str, shape: &str) -> Desktop {
        let any = || self.shapes.values().chain(self.screens.values()).next();
        self.screens.get(screen).or_else(|| self.shapes.get(shape)).or_else(any).cloned().unwrap_or_else(first)
    }

    /// Keeps a screen's desktop, for it and for the next of its shape.
    pub fn keep(&mut self, screen: &str, shape: &str, d: &Desktop) {
        self.screens.insert(screen.into(), d.clone());
        self.shapes.insert(shape.into(), d.clone());
    }

    /// Saves a desktop by name, over one of the same name.
    pub fn save(&mut self, name: &str, d: &Desktop) -> Result<(), &'static str> {
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
        if name.is_empty() {
            return Err("It needs a name");
        }
        self.saved.retain(|s| s.name != name);
        if self.saved.len() >= SAVED {
            return Err("There's no room for more saved desktops");
        }
        self.saved.push(Saved { name, desktop: d.clone() });
        Ok(())
    }

    pub fn saved(&self, name: &str) -> Option<&Desktop> {
        self.saved.iter().find(|s| s.name == name).map(|s| &s.desktop)
    }

    pub fn forget(&mut self, name: &str) -> bool {
        let n = self.saved.len();
        self.saved.retain(|s| s.name != name);
        self.saved.len() < n
    }

    /// Reads a file. A desktop that can't be read is left out and named, so
    /// one bad entry never takes the others with it; none if the whole can't.
    pub fn read(text: &str) -> Result<(Self, Vec<String>), String> {
        let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let v = v.as_object().ok_or("it isn't a list of widgets")?;
        let mut left = Vec::new();
        let mut map = |key: &str| {
            let mut out = BTreeMap::new();
            for (k, d) in v.get(key).and_then(Value::as_object).into_iter().flatten() {
                match desktop(d) {
                    Some(d) => drop(out.insert(k.clone(), d)),
                    None => left.push(format!("{key} {k}")),
                }
            }
            out
        };
        let (screens, shapes) = (map("screens"), map("shapes"));
        let mut saved: Vec<Saved> = Vec::new();
        for (n, s) in v.get("saved").and_then(Value::as_array).into_iter().flatten().enumerate() {
            match (s["name"].as_str(), s.get("desktop").and_then(desktop)) {
                (Some(name), Some(desktop)) if !name.trim().is_empty() && saved.iter().all(|x| x.name != name) => saved.push(Saved { name: name.into(), desktop }),
                _ => left.push(format!("saved {}", n + 1)),
            }
        }
        saved.truncate(SAVED);
        Ok((Self { version: VERSION, screens, shapes, saved }, left))
    }

    pub fn write(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Everything a widget would open when clicked: for a file that came from
    /// somewhere else, shown before it's taken in.
    pub fn opens(&self) -> Vec<String> {
        let all = self.screens.values().chain(self.shapes.values()).chain(self.saved.iter().map(|s| &s.desktop));
        let mut out: Vec<String> = all
            .flat_map(|d| d.items.iter())
            .map(|i| Look::of(&Own::new(), &tidy(i.own.clone(), true), false))
            .filter(|l| !l.to.trim().is_empty() && matches!(l.click, Click::App | Click::Web | Click::File))
            .map(|l| l.to.trim().to_string())
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

/// One desktop: widgets that can't be read, or aren't any more, are left out.
fn desktop(v: &Value) -> Option<Desktop> {
    let o = v.as_object()?;
    let read = |x: &Value| {
        let mut k: Kept = serde_json::from_value(x.clone()).ok()?;
        kind(&k.kind)?;
        k.own = tidy(k.own, true);
        Some(k)
    };
    Some(Desktop {
        items: o.get("items")?.as_array()?.iter().filter_map(read).take(MOST).collect(),
        shared: tidy(o.get("shared").and_then(Value::as_object).cloned().unwrap_or_default(), false),
        groups: o.get("groups").and_then(|g| serde_json::from_value(g.clone()).ok()).unwrap_or_default(),
        set: o.get("set").and_then(Value::as_str).unwrap_or_default().into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_file_comes_back_as_it_was() {
        let mut f = File::default();
        let mut d = first();
        d.items[0].own = json!({"tilt": 5.0, "note": "é\nü"}).as_object().cloned().unwrap();
        d.shared = json!({"font": "Book"}).as_object().cloned().unwrap();
        f.keep("A", "landscape", &d);
        f.save("  Mine ", &d).unwrap();
        let (back, left) = File::read(&f.write()).unwrap();
        assert_eq!((&back, left.len()), (&f, 0));
        assert!(back.saved("Mine").is_some());
        assert_eq!(back.of("another", "landscape"), d, "a new screen of the same shape gets the same");
        assert_eq!(back.of("another", "portrait"), d, "and of another shape, before it has its own");
        assert_eq!(File::default().of("A", "landscape"), first());
    }

    #[test]
    fn one_bad_entry_doesnt_take_the_rest_with_it() {
        let text = json!({"version": 2, "screens": {
            "A": {"items": [{"kind": "clock/plain"}, {"kind": "clock/gone"}, 7, {"kind": "day/note", "own": {"note": "hi", "tilt": 900, "toaster": 1}}]},
            "B": 5, "C": {"items": "x"}}, "saved": [{"name": "x"}, {"name": "ok", "desktop": {"items": []}}, {"name": "ok", "desktop": {"items": []}}]}).to_string();
        let (f, left) = File::read(&text).unwrap();
        let a = &f.screens["A"];
        assert_eq!(a.items.iter().map(|i| i.kind.as_str()).collect::<Vec<_>>(), ["clock/plain", "day/note"]);
        assert_eq!(a.items[1].own, json!({"note": "hi", "tilt": 90.0}).as_object().cloned().unwrap());
        assert_eq!((f.screens.len(), f.saved.len(), left.len()), (1, 1, 4), "{left:?}");
        for bad in ["", "{", "[]", "null", "\"x\""] {
            assert!(File::read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn what_a_click_opens_is_listed() {
        let mut d = first();
        d.items[0].own = json!({"click": "app", "to": "calc.exe"}).as_object().cloned().unwrap();
        let mut f = File::default();
        f.keep("A", "landscape", &d);
        d.items[0].own = json!({"click": "own", "to": "left.over"}).as_object().cloned().unwrap();
        f.save("b", &d).unwrap();
        assert_eq!(f.opens(), ["calc.exe"]);
    }
}
