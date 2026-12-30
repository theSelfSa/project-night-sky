//! What you changed, one line for each save: what it was, what it became and
//! when, so any of it can go back. It's kept beside the log on this PC, and
//! never says, or keeps, what a private value is.
//!
//! Undoing the last change to a setting puts the file's own lines back as they
//! were, letter for letter. If those lines have changed since, the setting
//! alone goes back to its place. Either way what the file comes to is checked
//! before it's saved.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use toml_edit::{DocumentMut, Item, Key, Table, TableLike};

use crate::config;

/// How many saves are kept.
const KEPT: usize = 150;
/// One setting changed again this soon after its first change is still that
/// change: a slider moved twice, a word typed again.
const SAME_CHANGE_MS: u64 = 60_000;
/// Values longer than this aren't shown, only put back.
const SHOWN: usize = 160;
/// More of the file than this isn't kept as lines.
const MOST_LINES_BYTES: usize = 48 * 1024;
/// Says more than anyone looking at a list should read: that it changed is
/// kept, and never what it was.
const PRIVATE: [&str; 3] = ["integrations", "calendar", "url"];
/// On its way to Credential Manager, so it's never kept here at all.
const NEVER: [&str; 3] = ["integrations", "obs", "password"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Change {
    path: Vec<String>,
    /// The setting as the file had it, name and all; nothing when unset.
    before: Option<String>,
    after: Option<String>,
    /// How many settings come before it where it is.
    #[serde(default)]
    index: usize,
    /// It changed, and that's all that's kept: this can't go back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    private: bool,
}

/// Lines of the file that changed: where they are now, what they were and are,
/// and the line on each side.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Lines {
    at: usize,
    was: Vec<String>,
    is: Vec<String>,
    above: Option<String>,
    below: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    id: u64,
    /// Seconds since 1970, of the first save in it.
    at: u64,
    /// What was done, when it was more than changing a setting.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    what: String,
    changes: Vec<Change>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lines: Option<Lines>,
}

impl Entry {
    fn can_go_back(&self) -> bool {
        self.changes.iter().any(|c| !c.private)
    }
}

pub struct History(PathBuf);

pub fn history() -> History {
    History(std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Project Night Sky").join("changes.json"))
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// One setting as text of its own, with its name and what's written around it.
fn pack(key: &Key, item: &Item) -> String {
    let mut doc = DocumentMut::new();
    doc.insert_formatted(key, item.clone());
    doc.to_string()
}

fn unpack(text: &str) -> Option<(Key, Item)> {
    let mut doc = text.parse::<DocumentMut>().ok()?;
    let name = doc.iter().next()?.0.to_string();
    doc.remove_entry(&name)
}

fn value_of(text: Option<&str>) -> Value {
    text.and_then(unpack).map_or(Value::Null, |(_, i)| config::item_json(&i))
}

fn starts(path: &[String], with: &[&str]) -> bool {
    path.iter().zip(with).all(|(a, b)| a == b)
}

/// The apps in the file, each by its name: changing one leaves the others'
/// lines alone. Nothing when they can't be told apart by it.
fn named(item: Option<&Item>) -> Option<Vec<(String, Item)>> {
    let list: Vec<(String, Item)> = config::apps_in(item).into_iter().map(|t| (config::name_of(&t).unwrap_or_default().to_string(), Item::Table(t))).collect();
    let names: BTreeSet<&String> = list.iter().map(|(n, _)| n).collect();
    let all = names.len() == list.len() && !names.iter().any(|n| n.is_empty());
    // A list that isn't of apps at all is taken whole too.
    let read = item.is_none_or(|i| i.is_array_of_tables() || !list.is_empty() || config::item_json(i) == json!([]));
    (all && read).then_some(list)
}

/// Every setting that isn't the same in both.
fn compare(before: &dyn TableLike, after: &dyn TableLike, at: &mut Vec<String>, out: &mut Vec<Change>) {
    let there = |t: &dyn TableLike, key: &str| t.get_key_value(key).filter(|(_, i)| !i.is_none()).map(|(k, i)| (k.clone(), i.clone()));
    let place = |t: &dyn TableLike, key: &str| t.iter().position(|(k, _)| k == key).unwrap_or(0);
    let keys: BTreeSet<&str> = before.iter().chain(after.iter()).map(|(k, _)| k).collect();
    for key in keys {
        let (was, is) = (there(before, key), there(after, key));
        let (was_item, is_item) = (was.as_ref().map(|(_, i)| i), is.as_ref().map(|(_, i)| i));
        if was_item.map(config::item_json) == is_item.map(config::item_json) {
            continue;
        }
        let path: Vec<String> = at.iter().cloned().chain([key.to_string()]).collect();
        if at.is_empty()
            && key == "app"
            && let (Some(was), Some(is)) = (named(was_item), named(is_item))
        {
            for name in was.iter().chain(&is).map(|(n, _)| n).collect::<BTreeSet<_>>() {
                let find = |list: &[(String, Item)]| list.iter().position(|(n, _)| n == name).map(|i| (i, list[i].1.clone()));
                let (was, is) = (find(&was), find(&is));
                let json = |i: &Option<(usize, Item)>| i.as_ref().map(|(_, i)| config::item_json(i));
                if json(&was) != json(&is) {
                    let text = |i: &Option<(usize, Item)>| i.as_ref().map(|(_, i)| pack(&Key::new("app"), i));
                    out.push(Change { path: vec!["app".into(), name.clone()], before: text(&was), after: text(&is), index: was.map_or(0, |(i, _)| i), private: false });
                }
            }
            continue;
        }
        // A private value is looked for however its table is written.
        let holds = |secret: &[&str]| path.len() < secret.len() && starts(&path, secret);
        let whole = |i: Option<&Item>| i.is_some_and(|i| i.is_value() && i.is_table_like());
        let opened = match (was_item, is_item) {
            (Some(a), Some(b)) => a.is_table_like() && b.is_table_like(),
            (a, b) => a.or(b).is_some_and(Item::is_table_like) && (!whole(a.or(b)) || holds(&PRIVATE) || holds(&NEVER)),
        };
        if opened {
            let empty = Table::new();
            let (a, b) = (was_item.and_then(Item::as_table_like), is_item.and_then(Item::as_table_like));
            at.push(key.to_string());
            compare(a.unwrap_or(&empty), b.unwrap_or(&empty), at, out);
            at.pop();
            continue;
        }
        if starts(&path, &NEVER) {
            continue;
        }
        let private = starts(&path, &PRIVATE);
        let text = |i: &Option<(Key, Item)>| i.as_ref().filter(|_| !private).map(|(k, i)| pack(k, i));
        out.push(Change { before: text(&was), after: text(&is), index: place(before, key), path, private });
    }
}

/// Every private value in a file, to keep its lines out of here.
fn secrets(doc: &DocumentMut) -> Vec<String> {
    let at = |path: [&str; 3]| path.iter().try_fold(doc.as_item(), |i, k| i.get(k)).and_then(|i| i.as_str().map(str::to_string));
    [at(PRIVATE), at(NEVER)].into_iter().flatten().filter(|s| !s.is_empty()).collect()
}

/// The lines two texts differ in. Nothing when they'd say something private:
/// a value, or a line that looks as if it had one, a comment too.
fn lines_between(before: &str, after: &str, private: &[String]) -> Option<Lines> {
    let (was, is): (Vec<&str>, Vec<&str>) = (before.split('\n').collect(), after.split('\n').collect());
    let same = was.iter().zip(&is).take_while(|(a, b)| a == b).count();
    let most = was.len().min(is.len()) - same;
    let end = was.iter().rev().zip(is.iter().rev()).take(most).take_while(|(a, b)| a == b).count();
    let own = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let lines = Lines {
        at: same,
        was: own(&was[same..was.len() - end]),
        is: own(&is[same..is.len() - end]),
        above: same.checked_sub(1).map(|i| is[i].to_string()),
        below: is.get(is.len() - end).map(|s| s.to_string()),
    };
    let all: Vec<&String> = lines.was.iter().chain(&lines.is).chain(&lines.above).chain(&lines.below).collect();
    let says = |l: &str| {
        let low = l.to_lowercase();
        low.contains("password") || low.contains("http") || private.iter().any(|s| l.contains(s.as_str()))
    };
    let size: usize = all.iter().map(|l| l.len()).sum();
    (size <= MOST_LINES_BYTES && !all.iter().any(|l| says(l))).then_some(lines)
}

impl Lines {
    /// The text with these lines as they were: where they are, or the nearest
    /// place that has the same ones with the same on each side.
    fn back(&self, text: &str) -> Option<String> {
        let now: Vec<&str> = text.split('\n').collect();
        let same = |at: usize| {
            let end = at + self.is.len();
            end <= now.len()
                && now[at..end].iter().zip(&self.is).all(|(a, b)| a == b)
                && at.checked_sub(1).map(|i| now[i]) == self.above.as_deref()
                && now.get(end).copied() == self.below.as_deref()
        };
        let at = (0..=now.len()).filter(|at| same(*at)).min_by_key(|at| at.abs_diff(self.at))?;
        let mut out: Vec<&str> = now[..at].to_vec();
        out.extend(self.was.iter().map(String::as_str));
        out.extend(&now[at + self.is.len()..]);
        Some(out.join("\n"))
    }
}

/// What a file comes to, a table with nothing in it being none.
fn meaning(doc: &DocumentMut) -> Value {
    fn bare(v: Value) -> Value {
        match v {
            Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, bare(v))).filter(|(_, v)| !v.as_object().is_some_and(serde_json::Map::is_empty)).collect()),
            v => v,
        }
    }
    bare(config::item_json(doc.as_item()))
}

/// What a setting is in the file now.
fn now_at(doc: &DocumentMut, path: &[String]) -> Value {
    if let [first, name] = path
        && first == "app"
    {
        return config::apps_in(doc.get("app")).into_iter().find(|t| config::name_of(t) == Some(name)).map_or(Value::Null, |t| config::item_json(&Item::Table(t)));
    }
    path.iter().try_fold(doc.as_item(), |i, k| i.get(k)).map_or(Value::Null, config::item_json)
}

/// Puts one setting back as it was; nothing takes it out of the file.
fn put(doc: &mut DocumentMut, c: &Change) -> Result<(), String> {
    let was = c.before.as_deref().map(|text| unpack(text).ok_or("That change can't be read any more")).transpose()?;
    if let [first, name] = &c.path[..]
        && first == "app"
    {
        // One that's still there goes back where it is now.
        let at = config::apps_in(doc.get("app")).iter().position(|t| config::name_of(t) == Some(name)).unwrap_or(c.index);
        config::remove_app(doc, name);
        if let Some((_, Item::Table(t))) = was {
            config::add_app_table(doc, t, at)?;
        }
        return Ok(());
    }
    config::set_item(doc, &c.path, was.map(|(key, item)| (key, item, c.index)))
}

fn touch(a: &[String], b: &[String]) -> bool {
    a.iter().zip(b).all(|(a, b)| a == b)
}

impl History {
    fn entries(&self) -> Vec<Entry> {
        std::fs::read_to_string(&self.0).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn save(&self, entries: &[Entry]) {
        let from = entries.len().saturating_sub(KEPT);
        if let (Some(dir), Ok(text)) = (self.0.parent(), serde_json::to_string(&entries[from..])) {
            let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&self.0, text));
        }
    }

    /// Keeps what a save changed, from the file's text before it and after.
    /// `what` names it when it isn't one setting. Gives the change's id when
    /// there is one that can go back.
    pub fn keep(&self, before: &str, after: &str, what: &str) -> Option<u64> {
        self.keep_at(before, after, what, now_ms())
    }

    fn keep_at(&self, before: &str, after: &str, what: &str, at: u64) -> Option<u64> {
        let is = after.parse::<DocumentMut>().ok()?;
        let mut entries = self.entries();
        let id = entries.last().map_or(1, |e| e.id + 1).max(at);
        // A file that couldn't be read is replaced, not changed: there are no
        // settings in it to go back to. A copy of it is in the backups.
        let Ok(was) = before.parse::<DocumentMut>() else {
            entries.push(Entry { id, at: at / 1000, what: what.to_string(), changes: Vec::new(), lines: None });
            self.save(&entries);
            return None;
        };
        let mut changes = Vec::new();
        compare(was.as_table(), is.as_table(), &mut Vec::new(), &mut changes);
        if changes.is_empty() {
            return None;
        }
        let private: Vec<String> = secrets(&was).into_iter().chain(secrets(&is)).collect();
        let entry = Entry { id, at: at / 1000, what: what.to_string(), changes, lines: lines_between(before, after, &private) };
        let one = |text: &Option<String>| !matches!(value_of(text.as_deref()), Value::Array(_) | Value::Object(_));
        let goes_on = |last: &Entry| {
            last.what == entry.what
                && at.saturating_sub(last.id) < SAME_CHANGE_MS
                && last.changes.len() == entry.changes.len()
                && last.changes.iter().zip(&entry.changes).all(|(a, b)| {
                    !a.private && !b.private && a.path == b.path && one(&a.before) && one(&a.after) && one(&b.after) && value_of(a.after.as_deref()) == value_of(b.before.as_deref())
                })
        };
        let Some(last) = entries.last_mut().filter(|last| goes_on(last)) else {
            let undoable = entry.can_go_back().then_some(id);
            entries.push(entry);
            self.save(&entries);
            return undoable;
        };
        let first = last.lines.as_ref().and_then(|l| l.back(before));
        last.lines = first.and_then(|first| lines_between(&first, after, &private));
        for (c, new) in last.changes.iter_mut().zip(entry.changes) {
            c.after = new.after;
        }
        // Back where it began: nothing was changed after all.
        last.changes.retain(|c| value_of(c.before.as_deref()) != value_of(c.after.as_deref()));
        let id = (!last.changes.is_empty()).then_some(last.id);
        if id.is_none() {
            entries.pop();
        }
        self.save(&entries);
        id
    }

    /// Puts back what one change had changed. Later changes to the same
    /// settings go with it, as there's nothing left for them to undo.
    /// `text` is the file as it is; `save` gets what it's to be, and the list
    /// is written only once that's done. Nothing is touched when a setting
    /// isn't what the last change left it at: that was someone's edit in the file.
    pub fn undo<T>(&self, text: &str, id: u64, save: impl FnOnce(&str) -> Result<T, String>) -> Result<T, String> {
        let entries = self.entries();
        let index = entries.iter().position(|e| e.id == id).ok_or("That change is no longer in the list")?;
        let gone: Vec<Change> = entries[index].changes.iter().filter(|c| !c.private).cloned().collect();
        if gone.is_empty() {
            return Err("What it was isn't kept, so this can't be undone".into());
        }
        let later = |c: &Change| !c.private && gone.iter().any(|g| touch(&g.path, &c.path));
        let mut doc: DocumentMut = text.parse().map_err(|e| format!("Your settings file has a problem: {e}"))?;
        let mut alone = true;
        for e in entries[index..].iter().rev() {
            let own = e.id == id;
            for c in e.changes.iter().filter(|c| if own { !c.private } else { later(c) }) {
                alone &= own;
                if now_at(&doc, &c.path) != value_of(c.after.as_deref()) {
                    return Err("It was changed in the settings file since, so it stays as it is".into());
                }
            }
            // The ones that came first go in first, so each finds its place.
            let mut back: Vec<&Change> = e.changes.iter().filter(|c| if own { !c.private } else { later(c) }).collect();
            back.sort_by_key(|c| c.index);
            for c in back {
                put(&mut doc, c)?;
            }
        }
        let meant = meaning(&doc);
        let comes_to = |text: &str| text.parse::<DocumentMut>().is_ok_and(|d| meaning(&d) == meant);
        let own_lines = entries[index].lines.as_ref().filter(|_| alone).and_then(|l| l.back(text)).filter(|t| comes_to(t));
        let new = own_lines.unwrap_or_else(|| if text.contains(nightsky_engine::STARTER.trim_end()) { config::render(&doc) } else { doc.to_string() });
        if !comes_to(&new) {
            return Err("It can't be put back without changing something else, so nothing was changed".into());
        }
        let done = save(&new)?;
        let mut left = Vec::new();
        for (i, mut e) in entries.into_iter().enumerate() {
            let had = e.changes.len();
            if i >= index {
                // What can't go back stays said.
                e.changes.retain(|c| c.private || !gone.iter().any(|g| touch(&g.path, &c.path)));
            }
            if had == 0 || !e.changes.is_empty() {
                left.push(e);
            }
        }
        self.save(&left);
        Ok(done)
    }

    /// The list for the window, the newest first.
    pub fn list(&self) -> Value {
        let shown = |text: &Option<String>| -> Value {
            let value = value_of(text.as_deref());
            if value.to_string().len() > SHOWN { json!({ "long": true }) } else { value }
        };
        let item = |c: &Change| {
            if c.private {
                json!({ "path": c.path, "private": true, "from": Value::Null, "to": Value::Null })
            } else {
                json!({ "path": c.path, "from": shown(&c.before), "to": shown(&c.after) })
            }
        };
        json!(self.entries().iter().rev().map(|e| json!({ "id": e.id, "at": e.at, "what": e.what, "undo": e.can_go_back(), "items": e.changes.iter().map(item).collect::<Vec<_>>() })).collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bench {
        history: History,
        text: String,
        at: u64,
    }

    impl Bench {
        fn new(name: &str, text: &str) -> Self {
            let file = std::env::temp_dir().join(format!("nightsky-changes-{name}-{}", std::process::id())).join("changes.json");
            let _ = std::fs::remove_file(&file);
            Self { history: History(file), text: text.to_string(), at: 1_000_000_000 }
        }

        /// A save, `wait` seconds after the last.
        fn save(&mut self, wait: u64, change: impl FnOnce(&mut DocumentMut)) -> Option<u64> {
            let mut doc: DocumentMut = self.text.parse().unwrap();
            change(&mut doc);
            let before = std::mem::replace(&mut self.text, doc.to_string());
            nightsky_engine::Config::parse(&self.text).unwrap_or_else(|e| panic!("{e}\n{}", self.text));
            self.at += wait * 1000;
            self.history.keep_at(&before, &self.text, "", self.at)
        }

        fn set(&mut self, wait: u64, path: &str, value: Value) -> Option<u64> {
            let path: Vec<String> = path.split('.').map(str::to_string).collect();
            self.save(wait, |doc| config::set_value(doc, &path, (!value.is_null()).then_some(&value)).unwrap())
        }

        fn undo_id(&mut self, id: u64) -> Result<(), String> {
            let mut new = None;
            let done = self.history.undo(&self.text, id, |text| {
                new = Some(text.to_string());
                Ok(())
            });
            self.text = new.unwrap_or_else(|| self.text.clone());
            done
        }

        fn undo(&mut self, back: usize) {
            let id = self.history.list()[back]["id"].as_u64().unwrap();
            self.undo_id(id).unwrap();
        }

        fn doc(&self) -> DocumentMut {
            self.text.parse().unwrap()
        }

        fn kept(&self) -> String {
            std::fs::read_to_string(&self.history.0).unwrap_or_default()
        }

        fn count(&self) -> usize {
            self.history.list().as_array().unwrap().len()
        }
    }

    #[test]
    fn a_change_goes_back_to_exactly_what_the_file_had() {
        let text = "[dock]\nheight = 48 # just right\n\n[glass.apps.\"a.exe\"]\non = true\n";
        let mut b = Bench::new("exact", text);
        b.set(100, "dock.height", json!(60));
        b.set(100, "dock.icon", json!(30));
        assert_eq!(b.history.list()[1]["items"][0], json!({ "path": ["dock", "height"], "from": 48, "to": 60 }));
        b.undo(1);
        assert_eq!(b.doc()["dock"]["height"].as_integer(), Some(48));
        assert_eq!(b.doc()["dock"]["icon"].as_integer(), Some(30), "only that one goes back");
        b.undo(0);
        assert_eq!(b.text, text);
        assert_eq!(b.count(), 0);
    }

    #[test]
    fn a_slider_moved_twice_is_one_change_and_back_again_is_none() {
        let mut b = Bench::new("slider", "");
        b.set(100, "island.size", json!(110));
        b.set(5, "island.size", json!(120));
        assert_eq!(b.count(), 1);
        assert_eq!(b.history.list()[0]["items"][0]["from"], Value::Null);
        assert_eq!(b.history.list()[0]["items"][0]["to"], json!(120));
        b.set(5, "island.size", Value::Null);
        assert_eq!(b.count(), 0);
        b.set(5, "island.size", json!(130));
        b.set(100, "island.size", json!(140));
        assert_eq!(b.count(), 2);
    }

    #[test]
    fn an_older_change_takes_the_later_ones_to_the_same_setting_with_it() {
        let mut b = Bench::new("older", "");
        b.set(100, "island.size", json!(110));
        b.set(100, "island.shift", json!(20));
        b.set(100, "island.size", json!(120));
        b.undo(2);
        assert_eq!(b.count(), 1);
        assert_eq!(b.text.trim(), "[island]\nshift = 20");
    }

    #[test]
    fn apps_go_back_one_by_one_with_all_they_had() {
        let text = "[[app]]\nname = \"A\"\nmatch = { exe = \"a.exe\" }\nintents.next = \"keys:n\"\n\n[[app]]\nname = \"B\"\ncontext = \"video\"\n";
        let mut b = Bench::new("apps", text);
        for name in ["A", "B"] {
            b.save(5, |doc| config::remove_app(doc, name));
        }
        assert_eq!(b.count(), 2, "two apps are two changes, however close");
        b.undo(1);
        let doc = b.doc();
        let apps = doc["app"].as_array_of_tables().unwrap();
        assert_eq!(apps.len(), 1);
        assert_eq!(config::item_json(&Item::Table(apps.get(0).unwrap().clone())), json!({ "name": "A", "match": { "exe": "a.exe" }, "intents": { "next": "keys:n" } }));
        assert!(nightsky_engine::Config::parse(&b.text).is_ok());
    }

    #[test]
    fn sets_and_starting_over_go_back_too_and_private_values_are_never_said() {
        let mut b = Bench::new("sets", "[[wallpaper_sets]]\nname = \"Calm\"\nfolders = [\"D:/x\"]\n\n[wallpaper_sets.rotation]\nwhen = \"hourly\"\n\n[integrations.calendar]\nurl = \"https://secret\"\n");
        let was = b.text.clone();
        b.text = String::new();
        assert!(b.history.keep_at(&was, "", "Start over", 5_000_000_000).is_some());
        let said = b.history.list();
        assert_eq!(said[0]["what"], "Start over");
        assert!(!said.to_string().contains("secret") && !b.kept().contains("secret"), "{said}");
        b.undo(0);
        // All but the address, which isn't kept to go back to.
        assert_eq!(b.text.trim(), "[[wallpaper_sets]]\nname = \"Calm\"\nfolders = [\"D:/x\"]\n\n[wallpaper_sets.rotation]\nwhen = \"hourly\"");
        assert_eq!((b.count(), &b.history.list()[0]["undo"]), (1, &json!(false)), "that it went is still said");
    }

    #[test]
    fn a_password_on_its_way_out_of_the_file_is_never_kept() {
        let mut b = Bench::new("password", "[integrations.obs]\nhost = \"h\"\npassword = \"hunter2\"\n");
        b.set(100, "integrations.obs.password", Value::Null);
        assert_eq!(b.count(), 0);
        b.set(100, "integrations.obs.host", json!("i"));
        assert!(!b.kept().contains("hunter2"));
    }

    #[test]
    fn a_change_that_cant_be_saved_stays_in_the_list() {
        let mut b = Bench::new("refused", "");
        b.set(100, "island.size", json!(110));
        let id = b.history.list()[0]["id"].as_u64().unwrap();
        assert!(b.history.undo(&b.text, id, |_| Err::<(), _>("no room".into())).is_err());
        assert_eq!(b.count(), 1);
        assert!(b.undo_id(7).is_err());
    }

    /// A file as people write them: comments, spacing of their own, tables on a
    /// line, dotted names, and apps with tables of their own.
    const BY_HAND: &str = r#"# My own file.

# --- desktop ---
[dock]   # the bar
height  =  48   # just right
# icons
icon=30
hide_except = [
    "vlc",   # films
    "mpv",
]

[controls]
map = { "ctrl+alt+j" = "keys:a", "ctrl+alt+k" = "keys:b" }   # on a line
dial = true

[[app]]
name = "One"
match = { exe = "one.exe" }

  [app.intents]   # set in
  next = "keys:1"

[[app]]
name = "Two"      # the second
context = "video"
intents.next = "keys:2"

[island]
size = 110

[[app]]
name = "Three"
[app.intents]
next = "keys:3"
[app.controls]
"ctrl+alt+u" = "keys:3"

[contexts.video]
top_left = { do = "keys:v", label = "V" }

[[wallpaper_sets]]
name = "Calm"   # mornings
folders = ["D:/x"]

[wallpaper_sets.rotation]
when = "hourly"


# the end
"#;

    #[test]
    fn whatever_is_changed_the_file_goes_back_letter_for_letter() {
        type Edit = (&'static str, Box<dyn Fn(&mut DocumentMut)>);
        let set = |path: &'static str, value: Value| -> Box<dyn Fn(&mut DocumentMut)> {
            Box::new(move |doc| config::set_value(doc, &path.split('.').map(str::to_string).collect::<Vec<_>>(), (!value.is_null()).then_some(&value)).unwrap())
        };
        let edits: Vec<Edit> = vec![
            ("a number", set("dock.height", json!(60))),
            ("taken out", set("dock.height", Value::Null)),
            ("a new one", set("dock.gap", json!(4))),
            ("a new table", set("glass.on", json!(true))),
            ("a list", set("dock.hide_except", json!(["mpv", "x"]))),
            ("the only one in a table", set("island.size", Value::Null)),
            ("a key on a line", Box::new(|d| config::set_mapping(d, "", "ctrl+alt+l", Some(&json!("keys:c"))).unwrap())),
            ("a key off a line", Box::new(|d| config::set_mapping(d, "", "ctrl+alt+j", None).unwrap())),
            ("every key", Box::new(|d| ["ctrl+alt+j", "ctrl+alt+k"].iter().for_each(|k| config::set_mapping(d, "", k, None).unwrap()))),
            ("a control", Box::new(|d| config::set_control(d, "video", "top_left", Some(&json!("keys:x"))).unwrap())),
            ("the first app", Box::new(|d| config::remove_app(d, "One"))),
            ("a middle app", Box::new(|d| config::remove_app(d, "Two"))),
            ("the last app", Box::new(|d| config::remove_app(d, "Three"))),
            ("an app's key", Box::new(|d| config::set_mapping(d, "app:Three", "ctrl+alt+u", None).unwrap())),
            ("what an app does", Box::new(|d| config::set_app(d, "One", &json!({ "context": "music", "intents": { "next": "keys:9", "previous": "keys:8" } })).unwrap())),
            ("an app more", Box::new(|d| config::add_app(d, "Four", "four.exe", "work", true).unwrap())),
            ("a set", set("wallpaper_sets", json!([{ "name": "Calm", "folders": ["D:/x", "D:/y"] }, { "name": "New" }]))),
            ("no sets", set("wallpaper_sets", json!([]))),
            ("all of it", Box::new(|d| *d = DocumentMut::new())),
        ];
        for (name, edit) in &edits {
            let mut b = Bench::new("by-hand", BY_HAND);
            let id = b.save(100, edit).unwrap_or_else(|| panic!("{name}"));
            assert_ne!(b.text, BY_HAND, "{name}");
            b.undo_id(id).unwrap();
            assert_eq!(b.text, BY_HAND, "{name}");
            // As it is saved, with the explanation put on top.
            let mut doc: DocumentMut = BY_HAND.parse().unwrap();
            edit(&mut doc);
            let mut b = Bench::new("by-hand", &config::render(&doc));
            let id = b.history.keep_at(BY_HAND, &b.text, "", 1_000_000).unwrap();
            b.undo_id(id).unwrap();
            assert_eq!(b.text, BY_HAND, "{name}");
        }
        // One after another and back again, the newest first; and with Windows' line ends.
        for text in [BY_HAND.to_string(), BY_HAND.replace('\n', "\r\n")] {
            let mut b = Bench::new("by-hand", &text);
            let mut texts = Vec::new();
            for (name, edit) in &edits {
                let before = b.text.clone();
                if let Some(id) = b.save(100, edit) {
                    texts.push((name, id, before));
                }
            }
            assert!(texts.len() > 12);
            for (name, id, before) in texts.into_iter().rev() {
                b.undo_id(id).unwrap_or_else(|e| panic!("{name}: {e}"));
                assert_eq!(b.text, before, "{name}");
            }
        }
    }

    #[test]
    fn a_change_leaves_whats_written_beside_it() {
        let mut b = Bench::new("beside", BY_HAND);
        b.set(100, "dock.height", json!(60));
        assert_eq!(b.text, BY_HAND.replace("height  =  48   # just right", "height  =  60   # just right"));
        b.set(100, "dock.hide_except", json!(["vlc", "mpv", "x"]));
        assert!(b.text.contains("    \"vlc\",   # films\n    \"mpv\",\n    \"x\",\n]"), "{}", b.text);
        b.save(100, |d| config::set_mapping(d, "", "ctrl+alt+l", Some(&json!("keys:c"))).unwrap());
        assert!(b.text.contains("map = { \"ctrl+alt+j\" = \"keys:a\", \"ctrl+alt+k\" = \"keys:b\", \"ctrl+alt+l\" = \"keys:c\" }   # on a line"), "{}", b.text);
        b.set(100, "wallpaper_sets", json!([{ "name": "Calm", "folders": ["D:/y"], "rotation": { "when": "hourly" } }]));
        assert!(b.text.contains("name = \"Calm\"   # mornings\nfolders = [\"D:/y\"]"), "{}", b.text);
    }

    #[test]
    fn an_older_app_goes_back_to_its_place_though_the_lines_round_it_changed() {
        for name in ["One", "Two", "Three"] {
            let mut b = Bench::new("place", BY_HAND);
            let id = b.save(100, |d| config::remove_app(d, name)).unwrap();
            // The others change, so the lines round it aren't the same any more.
            for other in ["One", "Two", "Three"].iter().filter(|o| **o != name) {
                b.save(100, |d| config::set_app(d, other, &json!({ "context": "work", "space_pauses": true })).unwrap());
            }
            b.set(100, "island.size", json!(120));
            b.undo_id(id).unwrap();
            let apps: Vec<Value> = config::apps_in(b.doc().get("app")).into_iter().map(|t| config::item_json(&Item::Table(t))).collect();
            assert_eq!(apps.iter().map(|a| a["name"].as_str().unwrap()).collect::<Vec<_>>(), ["One", "Two", "Three"], "{}", b.text);
            assert_eq!(apps.iter().map(|a| a["intents"]["next"].as_str().unwrap()).collect::<Vec<_>>(), ["keys:1", "keys:2", "keys:3"], "{}", b.text);
            assert_eq!(apps[2]["controls"], json!({ "ctrl+alt+u": "keys:3" }));
        }
    }

    #[test]
    fn a_setting_goes_back_to_its_place_with_its_comment_though_its_neighbour_changed() {
        let mut b = Bench::new("neighbour", "[dock]\n# tall\nheight = 48 # just right\nicon = 30\ngap = 2\n");
        let id = b.set(100, "dock.height", Value::Null).unwrap();
        b.set(100, "dock.icon", json!(20));
        b.undo_id(id).unwrap();
        assert_eq!(b.text, "[dock]\n# tall\nheight = 48 # just right\nicon = 20\ngap = 2\n");
    }

    #[test]
    fn undo_goes_back_one_change_and_never_an_older_one() {
        let mut b = Bench::new("which", "[dock]\nheight = 50\n");
        b.set(100, "dock.height", json!(60));
        b.set(120, "dock.height", json!(70));
        assert_eq!(b.set(10, "dock.height", json!(60)), None, "back where that began, so there's nothing to undo");
        assert_eq!((b.count(), b.doc()["dock"]["height"].as_integer()), (1, Some(60)));
        // The time doesn't start again with every step.
        let first = b.set(100, "dock.height", json!(61)).unwrap();
        assert_eq!(b.set(40, "dock.height", json!(62)), Some(first));
        let second = b.set(40, "dock.height", json!(63)).unwrap();
        assert_ne!(second, first);
        b.undo_id(second).unwrap();
        assert_eq!(b.doc()["dock"]["height"].as_integer(), Some(62));
    }

    #[test]
    fn a_parts_own_look_goes_back_whole() {
        let mut b = Bench::new("parts", "[appearance]\ntheme = \"sortie\"\n");
        let own = b.set(100, "appearance.parts", json!({ "menu": { "theme": "washi", "mode": "dark" } })).unwrap();
        let both = b.set(100, "appearance.parts", json!({ "menu": { "theme": "washi", "mode": "dark" }, "dock": { "theme": "sumi", "colour": "#2F6FD8" } })).unwrap();
        b.undo_id(both).unwrap();
        assert_eq!(config::item_json(&b.doc()["appearance"]["parts"]), json!({ "menu": { "theme": "washi", "mode": "dark" } }));
        b.undo_id(own).unwrap();
        assert_eq!(b.text.trim(), "[appearance]\ntheme = \"sortie\"");
    }

    #[test]
    fn lists_are_never_put_together() {
        let mut b = Bench::new("lists", "[launch]\nwallpapers = [\"D:/old\"]\n");
        b.set(100, "launch.wallpapers", json!(["D:/old", "D:/new"]));
        let id = b.set(5, "launch.wallpapers", json!(["D:/old"])).unwrap();
        b.undo_id(id).unwrap();
        assert_eq!(config::item_json(&b.doc()["launch"]["wallpapers"]), json!(["D:/old", "D:/new"]));
        assert_eq!(b.count(), 1);
    }

    #[test]
    fn all_back_to_built_in_and_undone_keeps_every_key_through_the_next_change() {
        let mut b = Bench::new("all-keys", "[controls]\nmap = { \"ctrl+alt+j\" = \"keys:a\", \"ctrl+alt+k\" = \"keys:b\" }\n");
        let id = b.save(100, |d| ["ctrl+alt+j", "ctrl+alt+k"].iter().for_each(|k| config::set_mapping(d, "", k, None).unwrap())).unwrap();
        b.undo_id(id).unwrap();
        b.save(5, |d| config::set_mapping(d, "", "ctrl+alt+l", Some(&json!("keys:c"))).unwrap());
        assert_eq!(config::item_json(&b.doc()["controls"]["map"]), json!({ "ctrl+alt+j": "keys:a", "ctrl+alt+k": "keys:b", "ctrl+alt+l": "keys:c" }));
    }

    #[test]
    fn a_private_value_is_never_kept_however_its_written() {
        for text in [
            "[integrations]\nobs = { host = \"h\", password = \"hunter2\" }\ncalendar = { url = \"https://secret/a\" }\n",
            "integrations = { obs = { host = \"h\", password = \"hunter2\" }, calendar = { url = \"https://secret/a\" } }\n",
            "integrations.obs.password = \"hunter2\" # hunter2\nintegrations.obs.host = \"h\"\nintegrations.calendar.url = \"https://secret/a\"\n",
            "[integrations.obs]\nhost = \"h\"\npassword = \"hunter2\"\n[integrations.calendar]\n# url = \"https://secret/old\"\nurl = \"https://secret/a\"\n",
        ] {
            let mut b = Bench::new("private", text);
            b.set(100, "integrations.obs.host", json!("i"));
            assert_eq!(b.set(100, "integrations.calendar.url", json!("https://secret/b")), None, "nothing to offer");
            assert_eq!(b.set(100, "integrations.calendar.url", Value::Null), None);
            b.save(100, |d| {
                config::take_obs_password(d);
            });
            b.save(100, |d| *d = DocumentMut::new());
            let said = b.history.list();
            assert!(!b.kept().contains("hunter2") && !b.kept().contains("secret"), "{}", b.kept());
            assert!(said.as_array().unwrap().iter().any(|e| e["items"][0]["private"] == true && e["undo"] == false), "{said}");
            let id = said.as_array().unwrap().iter().find(|e| e["items"][0]["private"] == true).unwrap()["id"].as_u64().unwrap();
            assert!(b.undo_id(id).is_err());
        }
    }

    #[test]
    fn an_edit_made_in_the_file_is_never_undone() {
        let mut b = Bench::new("elsewhere", "[dock]\nheight = 48\n");
        let id = b.set(100, "dock.height", json!(60)).unwrap();
        b.text = b.text.replace("60", "55");
        let now = b.text.clone();
        assert!(b.undo_id(id).is_err());
        assert_eq!((b.text.clone(), b.count()), (now, 1));
    }

    #[test]
    fn a_file_that_couldnt_be_read_is_said_to_be_replaced_and_nothing_goes_back_to_it() {
        let mut b = Bench::new("broken", "");
        assert_eq!(b.history.keep_at("not [ toml", "[dock]\nheight = 48\n", "The last copy that worked", 2_000_000_000), None);
        assert_eq!((b.count(), &b.history.list()[0]["undo"]), (1, &json!(false)));
        b.text = "[dock]\nheight = 48\n".into();
        b.at = 3_000_000_000;
        let id = b.set(100, "dock.height", json!(60)).unwrap();
        b.undo_id(id).unwrap();
        assert_eq!((b.text.as_str(), b.count()), ("[dock]\nheight = 48\n", 1));
    }
}
