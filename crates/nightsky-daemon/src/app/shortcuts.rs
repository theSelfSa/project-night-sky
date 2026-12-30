//! Keyboard shortcuts: the mapped ones, which follow the app in front, and the
//! keys that drive what's open, which are only taken while something is.

use std::collections::{HashMap, HashSet};

use nightsky_engine::{Binding, Controls, Hand};
use nightsky_protocol::Control;
use nightsky_win::hotkeys::{self, Hotkey};
use nightsky_win::layouts::Layout;

use super::App;
use crate::log;

/// Ids from here on are the keys that drive what's open.
const OPEN_KEYS: i32 = 0x4000;
/// And from here, mods' hotkey fields.
const MOD_KEYS: i32 = 0x5000;

/// What one of the keys for what's open does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drive {
    Previous,
    Next,
    Pick,
    Back,
}

#[derive(Debug, Default)]
pub(super) struct Shortcuts {
    /// What's taken now: its name, what it does and how it's taken.
    mapped: HashMap<i32, (String, Binding, Hotkey)>,
    next_id: i32,
    open_keys: HashMap<i32, Drive>,
    /// Mapped keys something else has, each said once.
    taken: HashSet<String>,
    /// The layouts you have, by handle, as last read, and their names.
    layouts: Option<Vec<isize>>,
    named: Vec<Layout>,
    /// What each chord types on them, as asked so far.
    types: HashMap<Hotkey, Option<(String, String)>>,
    /// Built-in keys left to the keyboard, as last decided.
    typing: Vec<Typing>,
    /// Mods' hotkeys: (mod, its field, the combination), by id.
    mod_keys: HashMap<i32, (String, String, String)>,
    /// What mods last asked for, whether it could be had or not.
    mod_wanted: Vec<(String, String, String)>,
}

/// A built-in key left to the keyboard: on `layout` it types `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Typing {
    pub key: String,
    pub layout: String,
    pub text: String,
}

type Wanted = HashMap<String, (Binding, Hotkey)>;

/// Splits what's wanted into what's taken and the built-in keys left to the
/// keyboard, because on one of your layouts they type a character a shortcut
/// would take away (Ctrl+Alt+Shift+A is AltGr+Shift+A: Ą in Polish). Your
/// own keys are always taken: you chose them.
fn leave_typing(wanted: Wanted, built_in: impl Fn(&str) -> bool, mut types: impl FnMut(Hotkey) -> Option<(String, String)>) -> (Wanted, Vec<Typing>) {
    let mut left = Vec::new();
    let take = wanted
        .into_iter()
        .filter(|(name, (_, hotkey))| match built_in(name).then(|| types(*hotkey)).flatten() {
            Some((layout, text)) => {
                left.push(Typing { key: name.clone(), layout, text });
                false
            }
            None => true,
        })
        .collect();
    left.sort_by(|a, b| a.key.cmp(&b.key));
    (take, left)
}

impl Shortcuts {
    /// Takes these mappings, and gives back what's no longer one. Only what
    /// changed is touched: a window change is frequent, and most keep their map.
    fn sync(&mut self, window: isize, wanted: Wanted) {
        // A key no longer wanted (turned off, or left to the keyboard) isn't another app's problem.
        self.taken.retain(|name| wanted.contains_key(name));
        self.mapped.retain(|id, (name, binding, _)| {
            let keep = wanted.get(name).is_some_and(|(b, _)| b == binding);
            if !keep {
                hotkeys::unregister(window, *id);
            }
            keep
        });
        for (name, (binding, hotkey)) in wanted {
            if self.mapped.values().any(|(have, ..)| *have == name) {
                continue;
            }
            self.next_id = (self.next_id % (OPEN_KEYS - 1)) + 1;
            if hotkey.register(window, self.next_id, binding.repeats()) {
                self.taken.remove(&name);
                self.mapped.insert(self.next_id, (name, binding, hotkey));
            } else if self.taken.insert(name.clone()) {
                log::warn(format!("shortcut {name} is taken by something else"));
            }
        }
    }

    /// Takes the hotkeys mods with `input.hotkeys` set in their pages; one the
    /// mapping or something else has already is logged and left.
    fn sync_mod_keys(&mut self, window: isize, wanted: &[(String, String, String)]) {
        // One that was taken is tried again, and said only the first time.
        let same = self.mod_wanted == wanted;
        if same && self.mod_keys.len() == wanted.len() {
            return;
        }
        self.mod_wanted = wanted.to_vec();
        for id in self.mod_keys.keys() {
            hotkeys::unregister(window, *id);
        }
        self.mod_keys.clear();
        let mut id = MOD_KEYS;
        for (owner, key, combo) in wanted {
            let Some(hotkey) = Hotkey::parse(combo) else {
                if !same {
                    log::warn(format!("mod {owner}: {key} isn't a key Project Night Sky can take ({combo})"));
                }
                continue;
            };
            if hotkey.register(window, id, false) {
                self.mod_keys.insert(id, (owner.clone(), key.clone(), combo.clone()));
                id += 1;
            } else if !same {
                log::warn(format!("mod {owner}: {combo} is taken by something else"));
            }
        }
    }

    fn sync_open_keys(&mut self, window: isize, on: bool, controls: &Controls) {
        if on == !self.open_keys.is_empty() {
            return;
        }
        if !on {
            for id in self.open_keys.keys() {
                hotkeys::unregister(window, *id);
            }
            self.open_keys.clear();
            return;
        }
        let keys = &controls.wheel;
        let drives = [(&keys.previous, Drive::Previous), (&keys.next, Drive::Next), (&keys.pick, Drive::Pick), (&keys.back, Drive::Back)];
        let mut id = OPEN_KEYS;
        for (names, drive) in drives {
            for hotkey in names.0.iter().filter_map(|name| Hotkey::parse(name)) {
                let repeats = matches!(drive, Drive::Previous | Drive::Next);
                if hotkey.register(window, id, repeats) {
                    self.open_keys.insert(id, drive);
                    id += 1;
                }
            }
        }
    }

    /// The layouts you have now. Their names and what keys type on them are
    /// read again only when one is added or removed: switching between them
    /// changes nothing, as every one you have counts.
    fn know_layouts(&mut self, now: Vec<isize>) {
        if self.layouts.as_ref() != Some(&now) {
            self.named = nightsky_win::layouts::named();
            self.types.clear();
            self.layouts = Some(now);
        }
    }

    fn types(&mut self, hotkey: Hotkey) -> Option<(String, String)> {
        let named = &self.named;
        self.types.entry(hotkey).or_insert_with(|| hotkey.typing(named)).clone()
    }

    /// Says each key newly left to the keyboard once, in the log.
    fn leave(&mut self, typing: Vec<Typing>) {
        for t in typing.iter().filter(|t| !self.typing.contains(t)) {
            log::info(format!("shortcut {} types {} on {}: left to the keyboard", t.key, t.text, t.layout));
        }
        self.typing = typing;
    }

    pub(super) fn typing(&self) -> serde_json::Value {
        self.typing.iter().map(|t| serde_json::json!({ "key": t.key, "layout": t.layout, "text": t.text })).collect()
    }

    pub(super) fn taken(&self) -> Vec<String> {
        let mut taken: Vec<String> = self.taken.iter().cloned().collect();
        taken.sort();
        taken
    }
}

impl App {
    /// Follows the mapping for the app in front. Paused, every key goes back.
    pub(super) fn sync_shortcuts(&mut self) {
        let on = self.engine.config().controls.keyboard && !self.paused();
        let wanted = self.engine.bindings().into_iter().filter(|_| on).filter_map(|(name, binding)| Some((name.clone(), (binding, Hotkey::parse(&name)?)))).collect();
        self.shortcuts.know_layouts(nightsky_win::layouts::installed());
        let (engine, shortcuts) = (&self.engine, &mut self.shortcuts);
        let (take, typing) = leave_typing(wanted, |name| engine.built_in_key(name), |hotkey| shortcuts.types(hotkey));
        self.shortcuts.leave(typing);
        self.shortcuts.sync(self.hwnd.0 as isize, take);
        self.sync_mouse();
        self.sync_hold();
        self.sync_open_keys();
        let mods = if self.paused() { Vec::new() } else { self.mods.hotkeys().to_vec() };
        self.shortcuts.sync_mod_keys(self.hwnd.0 as isize, &mods);
    }

    /// Takes the keys for what's open while another hand than the dial has it.
    pub(super) fn sync_open_keys(&mut self) {
        let hand = self.engine.hand();
        let on = (self.engine.modal() || (self.nav.takes_keys() && hand != Hand::Dial)) && self.engine.config().controls.keyboard;
        let window = self.hwnd.0 as isize;
        let controls = self.engine.config().controls.clone();
        self.shortcuts.sync_open_keys(window, on, &controls);
        self.sync_mouse_capture();
    }

    pub(super) fn on_shortcut(&mut self, id: i32) {
        if let Some((owner, key, _)) = self.shortcuts.mod_keys.get(&id).cloned() {
            self.mods.send(crate::mods::Event::Hotkey { to: owner, key });
            return;
        }
        let now = self.now();
        if let Some(drive) = self.shortcuts.open_keys.get(&id).copied() {
            match drive {
                Drive::Previous => self.on_hand(Hand::Keyboard, Control::KnobLeft, true, now),
                Drive::Next => self.on_hand(Hand::Keyboard, Control::KnobRight, true, now),
                Drive::Pick => self.press_for(Hand::Keyboard, Control::KnobPress, now),
                Drive::Back if self.nav.on() => self.press_for(Hand::Keyboard, Control::TopMiddle, now),
                Drive::Back => {
                    let effects = self.engine.quiet();
                    self.apply(effects);
                }
            }
        } else if let Some((_, binding, _)) = self.shortcuts.mapped.get(&id).cloned() {
            match binding {
                Binding::Control(control) if control.is_rotation() => self.on_hand(Hand::Keyboard, control, true, now),
                Binding::Control(control) => self.press_for(Hand::Keyboard, control, now),
                Binding::Item(item) => {
                    // A shortcut has no key-up, so its wheels are tapped ones.
                    let down = self.engine.on_bound(Hand::Keyboard, &item, true, now);
                    self.apply(down);
                    let up = self.engine.on_bound(Hand::Keyboard, &item, false, now);
                    self.apply(up);
                }
            }
        }
        self.schedule_tick();
    }

    /// Down and straight back up.
    pub(super) fn press_for(&mut self, hand: Hand, control: Control, now: u64) {
        self.on_hand(hand, control, true, now);
        self.on_hand(hand, control, false, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ctrl+Space is free for a launcher (Flow Launcher, moved off the Win
    /// key for Project Night Sky's Start): no key combination anywhere in the built-in
    /// settings is it, whether taken, taken only while something is open,
    /// in a context or an app, or sent.
    #[test]
    fn ctrl_space_is_not_ours() {
        let ctrl_space = Hotkey::parse("ctrl+space").unwrap();
        let combos: Vec<&str> = nightsky_engine::DEFAULTS.split(|c: char| !(c.is_ascii_alphanumeric() || c == '+')).filter(|t| t.contains('+')).collect();
        assert!(combos.contains(&"ctrl+alt+shift+space"), "the built-in keys were read");
        for combo in combos {
            assert_ne!(Hotkey::parse(combo), Some(ctrl_space), "{combo}");
        }
    }

    fn wanted(keys: &[&str]) -> Wanted {
        keys.iter().map(|k| (k.to_string(), (Binding::Control(Control::KnobPress), Hotkey::parse(k).unwrap()))).collect()
    }

    /// What Ctrl+Alt+Shift types on Polish (Programmers), from its layout file.
    fn polish(hotkey: Hotkey) -> Option<(String, String)> {
        (Some(hotkey) == Hotkey::parse("ctrl+alt+shift+a")).then(|| ("Polish (Programmers)".into(), "{104}".into()))
    }

    #[test]
    fn a_built_in_key_that_types_on_your_layout_is_left_to_the_keyboard() {
        let (take, left) = leave_typing(wanted(&["ctrl+alt+shift+a", "ctrl+alt+shift+k"]), |_| true, polish);
        assert_eq!(take.keys().collect::<Vec<_>>(), ["ctrl+alt+shift+k"]);
        assert_eq!(left, [Typing { key: "ctrl+alt+shift+a".into(), layout: "Polish (Programmers)".into(), text: "{104}".into() }]);
    }

    #[test]
    fn your_own_key_is_taken_even_where_it_types() {
        let (take, left) = leave_typing(wanted(&["ctrl+alt+shift+a"]), |_| false, polish);
        assert!(take.contains_key("ctrl+alt+shift+a"));
        assert!(left.is_empty());
    }

    #[test]
    fn on_layouts_where_nothing_types_every_key_is_taken() {
        let keys = ["ctrl+alt+shift+space", "ctrl+alt+shift+a", "ctrl+alt+shift+equals", "ctrl+alt+shift+1"];
        let (take, left) = leave_typing(wanted(&keys), |_| true, |_| None);
        assert_eq!(take.len(), keys.len());
        assert!(left.is_empty());
    }

    #[test]
    fn a_layout_added_or_removed_is_asked_about_again() {
        let mut s = Shortcuts::default();
        s.know_layouts(vec![1]);
        let a = Hotkey::parse("ctrl+alt+shift+a").unwrap();
        s.types.insert(a, Some(("Polish (Programmers)".into(), "{104}".into())));
        s.know_layouts(vec![1]);
        assert!(s.types.contains_key(&a), "the same layouts: what was asked stands");
        s.know_layouts(vec![1, 2]);
        assert!(s.types.is_empty(), "one more: asked again");
    }

    #[test]
    fn a_key_left_to_the_keyboard_is_no_longer_said_to_be_taken() {
        let mut s = Shortcuts::default();
        s.taken.insert("ctrl+alt+shift+a".into());
        s.sync(0, Wanted::new());
        assert!(s.taken().is_empty());
    }
}
