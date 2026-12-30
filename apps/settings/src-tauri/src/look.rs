//! The look as one thing: changed, tried, undone, and kept in a file of its
//! own to share (`.nightsky-vibe`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nightsky_engine::vibe_config::{Glass, LightDark, OwnLook};
use nightsky_engine::{Appearance, Config};
use nightsky_theme::look::{Look, Source};
use nightsky_theme::{AccentSource, Mode, Pack, Theme, hex, parse_hex, read_pack, store, valid_id};
use serde_json::{Map, Value, json};
use toml_edit::DocumentMut;

use crate::config;

/// What makes a look, in `[appearance]`. Pointers on or off and the size are
/// about you and your screen, not the look.
const KEYS: [&str; 14] = ["theme", "glass", "colour", "colour_all", "layers", "switcher", "start", "menu", "mode", "light_from", "dark_from", "mode_windows", "font", "parts"];
/// The part of it a vibe carries: light and dark follow your day, not someone
/// else's, so does a font for reading, and a part that keeps its own look keeps it.
const SHARED: usize = 8;
/// How many looks Undo goes back over.
const MOST_UNDO: usize = 20;
const FORMAT: u64 = 1;
/// Far more than a look with a few themes takes.
const MOST_BYTES: usize = 2 << 20;

fn local(file: &str) -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Project Night Sky").join(file)
}

/// Changes some of the look: each key given is set, or taken out by a null.
/// `sounds` is the sound pack.
pub fn change(doc: &mut DocumentMut, patch: &Value) -> Result<(), String> {
    let patch = patch.as_object().ok_or("not a look")?;
    for (key, value) in patch {
        let path: Vec<String> = match key.as_str() {
            "sounds" => vec!["sounds".into(), "pack".into()],
            k if KEYS.contains(&k) => vec!["appearance".into(), k.into()],
            other => return Err(format!("{other} isn't part of a look")),
        };
        config::set_value(doc, &path, None)?;
        put(doc, &path, value)?;
    }
    Ok(())
}

/// Writes a value, and what's inside one, key by key. Off, empty and unset
/// are one: the file keeps only what's chosen.
fn put(doc: &mut DocumentMut, path: &[String], value: &Value) -> Result<(), String> {
    match value {
        Value::Null | Value::Bool(false) => Ok(()),
        Value::String(s) if s.is_empty() => Ok(()),
        Value::Object(inside) => inside.iter().try_for_each(|(key, value)| put(doc, &[path, std::slice::from_ref(key)].concat(), value)),
        _ => config::set_value(doc, path, Some(value)),
    }
}

/// The whole look as a patch that brings it back.
fn snapshot(doc: &DocumentMut) -> Result<Value, String> {
    Ok(whole(&Config::parse(&doc.to_string())?))
}

fn whole(config: &Config) -> Value {
    let all = serde_json::to_value(&config.appearance).unwrap_or_default();
    let mut out: Map<String, Value> = KEYS.iter().map(|k| (k.to_string(), all[*k].clone())).collect();
    out.insert("sounds".into(), json!(config.sounds.pack));
    Value::Object(out)
}

/// The looks before this one, the newest last.
struct History(PathBuf);

impl History {
    fn looks(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.0).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// Those there are to go back to from `now`: a change that was undone, or
    /// never saved, leaves the look you have as the last one.
    fn before(&self, now: &Value) -> Vec<Value> {
        let mut looks = self.looks();
        while looks.last() == Some(now) {
            looks.pop();
        }
        looks
    }

    fn save(&self, looks: &[Value]) {
        if let (Some(dir), Ok(text)) = (self.0.parent(), serde_json::to_string(looks)) {
            let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&self.0, text));
        }
    }

    /// Keeps the look as it was before a change, when the change was one.
    fn keep(&self, before: Value, after: &Value) {
        if before == *after {
            return;
        }
        let mut looks = self.before(&before);
        looks.push(before);
        let extra = looks.len().saturating_sub(MOST_UNDO);
        self.save(&looks[extra..]);
    }

    fn back(&self, doc: &mut DocumentMut) -> Result<(), String> {
        let mut looks = self.before(&snapshot(doc)?);
        let last = looks.pop().ok_or("No earlier look to go back to")?;
        change(doc, &last)?;
        self.save(&looks);
        Ok(())
    }
}

fn history() -> History {
    History(local("look-history.json"))
}

/// Runs a change to the settings, and keeps the look from before it for Undo.
pub fn undoably(doc: &mut DocumentMut, make: impl FnOnce(&mut DocumentMut) -> Result<(), String>) -> Result<(), String> {
    let before = snapshot(doc);
    make(doc)?;
    if let (Ok(before), Ok(after)) = (before, snapshot(doc)) {
        history().keep(before, &after);
    }
    Ok(())
}

pub fn undo(doc: &mut DocumentMut) -> Result<(), String> {
    history().back(doc)
}

/// What the background app last said of now: whether it's dark, and the
/// wallpaper's colour.
fn told() -> Value {
    std::fs::read_to_string(local("look-now.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn plain() -> bool {
    local("plain-look").exists()
}

/// Light or dark, as the look has it now.
fn mode_of(look: &Appearance, told: &Value, windows: Mode) -> Mode {
    match look.light_dark() {
        LightDark::Light => Mode::Light,
        LightDark::Dark => Mode::Dark,
        LightDark::Windows => windows,
        LightDark::Wallpaper => match told["wallpaper_dark"].as_bool() {
            Some(true) => Mode::Dark,
            Some(false) => Mode::Light,
            None => windows,
        },
        LightDark::Sun | LightDark::Hours { .. } => match told["dark"].as_bool() {
            Some(true) => Mode::Dark,
            Some(false) => Mode::Light,
            None => windows,
        },
    }
}

/// The same, for the look you have.
pub fn mode_now() -> Mode {
    let look = config::load().ok().and_then(|doc| Config::parse(&doc.to_string()).ok()).map(|c| c.look()).unwrap_or_default();
    mode_of(&look, &told(), crate::themes::windows_mode())
}

/// What a look is drawn with now: your own themes, and what the background
/// app and Windows say of light and colour.
struct Now<'a> {
    mine: &'a [Pack],
    told: &'a Value,
    windows: Mode,
    accent: Option<u32>,
    /// Windows lets anything be see-through now.
    clear: bool,
}

impl Now<'_> {
    /// The colour a look takes from outside it, if it does.
    fn colour(&self, source: Source) -> Option<u32> {
        match source {
            Source::Follow(AccentSource::Wallpaper) => self.told["wallpaper"].as_str().and_then(parse_hex),
            Source::Windows => self.accent,
            _ => None,
        }
    }

    /// A look, or a part's own, as the background app draws it.
    fn theme(&self, look: &Appearance) -> Theme {
        let mode = mode_of(look, self.told, self.windows);
        let asked = Look { theme: look.drawn(), layers: &look.layers, source: Source::read(look.colour.as_deref().unwrap_or_default()), all: look.colour_all, turn: look.turns(), glass: if self.clear { look.see() } else { Some(0.0) } };
        let (theme, _) = nightsky_theme::look::draw(asked, self.mine, mode, |source| self.colour(source));
        match look.font() {
            Some(font) => theme.lettered(font),
            None => theme,
        }
    }

    fn values(&self, look: &Appearance) -> BTreeMap<String, String> {
        self.theme(look).values().into_iter().collect()
    }

    /// Every value of each part's own look.
    fn own(&self, look: &Appearance) -> BTreeMap<String, BTreeMap<String, String>> {
        look.parts.keys().filter_map(|part| look.of_part(part).map(|(l, _)| (part.clone(), self.theme(&l).values().into_iter().collect()))).collect()
    }

    /// The look as it is this moment, for a part to keep: a colour from the
    /// wallpaper or Windows is that very colour, and light stays light.
    fn kept(&self, look: &Appearance) -> OwnLook {
        let theme = self.theme(look);
        let from = match (Source::read(look.colour.as_deref().unwrap_or_default()), theme.accent_from) {
            (Source::Theme, Some(from)) => Source::Follow(from),
            (source, _) => source,
        };
        let colour = match from {
            Source::Theme => None,
            Source::Picked(c) => Some(c),
            // A song's colour is the island's to know: without one it's the theme's.
            from => Some(self.colour(from).unwrap_or(theme.signal)),
        };
        let all = look.colour_all && !matches!(from, Source::Theme | Source::Follow(AccentSource::Cover));
        OwnLook { theme: look.theme.clone(), colour: colour.map(hex), colour_all: all, layers: look.layers.clone(), glass: look.glass, mode: Some(if theme.mode() == Mode::Light { "light" } else { "dark" }.into()), font: look.font.clone() }
    }
}

/// A look's values, each part's own, and what a part would keep of it.
fn drawn(look: &Appearance) -> Value {
    let (mine, told) = (crate::themes::mine(), told());
    let now = Now { mine: &mine, told: &told, windows: crate::themes::windows_mode(), accent: nightsky_win::system::accent_colour(), clear: nightsky_win::system::see_through() };
    json!({ "values": now.values(look), "own": now.own(look), "keep": now.kept(look), "solid": !now.clear })
}

/// `[appearance]` for the window: the settings, what they come to, and how
/// many looks Undo has.
pub fn model(config: &Config) -> Value {
    let look = config.look();
    let mut out = serde_json::to_value(&look).unwrap_or_default();
    let plain = plain();
    let drawn = if plain { Appearance { mode: look.mode.clone(), light_from: look.light_from.clone(), dark_from: look.dark_from.clone(), ..Appearance::default() } } else { look };
    out["pointers"] = json!(config.themed_pointers());
    for (key, value) in self::drawn(&drawn).as_object_mut().into_iter().flatten() {
        out[key] = value.take();
    }
    out["plain"] = json!(plain);
    out["light"] = json!(mode_of(&drawn, &told(), crate::themes::windows_mode()) == Mode::Light);
    out["undo"] = json!(history().before(&whole(config)).len());
    out
}

/// The look as a file: what's chosen, its sounds, and your own themes it's
/// made of. Never a program, a path, a picture or a font.
pub fn pack(doc: &DocumentMut, name: &str, themes: &Path) -> Result<String, String> {
    let config = Config::parse(&doc.to_string())?;
    let all = snapshot(doc)?;
    let mut look: Map<String, Value> = KEYS[..SHARED].iter().map(|k| (k.to_string(), all[*k].clone())).filter(|(_, v)| !v.is_null()).collect();
    look.insert("theme".into(), json!(config.theme_id()));
    let mut ids: Vec<String> = config.appearance.layers.values().cloned().collect();
    ids.push(config.theme_id().to_string());
    ids.sort();
    ids.dedup();
    let mut own = Vec::new();
    for id in ids.iter().filter(|id| themes.join(id).join(store::MANIFEST).is_file()) {
        let text = store::export(themes, id).map_err(|e| e.to_string())?;
        own.push(serde_json::from_str::<Value>(&text).map_err(|e| e.to_string())?);
    }
    let vibe = json!({ "nightsky_vibe": FORMAT, "name": name, "look": look, "sounds": config.sounds.pack, "themes": own });
    serde_json::to_string_pretty(&vibe).map(|t| t + "\n").map_err(|e| e.to_string())
}

/// Reads a vibe: its name, and the change that puts it on. Its themes are
/// checked as any import is and come in under ids of their own; one you
/// already have, value for value, is used as it is.
pub fn unpack(text: &str, themes: &Path) -> Result<(String, Value), String> {
    if text.len() > MOST_BYTES {
        return Err("That file is too large to be a vibe".into());
    }
    let vibe: Value = serde_json::from_str(text.trim_start_matches('\u{FEFF}')).map_err(|_| "That isn't a vibe")?;
    match vibe["nightsky_vibe"].as_u64() {
        Some(1..=FORMAT) => {}
        Some(_) => return Err("That vibe is from a newer Project Night Sky".into()),
        None => return Err("That isn't a vibe".into()),
    }
    let word = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty() && s.len() <= 64).map(str::to_string);
    let from = vibe["look"].as_object().ok_or("That vibe has no look in it")?;
    // All of it is looked at before any of it is brought in.
    let carried: Vec<(String, String)> = vibe["themes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| {
            let id = word(&t["id"]).filter(|id| valid_id(id)).ok_or("A theme in that vibe has no name")?;
            let text = t.to_string();
            match read_pack(&text, &id) {
                (Some(_), _) => Ok((id, text)),
                (None, why) => Err(format!("A theme in that vibe can't be read: {}", why.first().map_or("", |p| p.message.as_str()))),
            }
        })
        .collect::<Result<_, String>>()?;
    let mut now: BTreeMap<String, String> = BTreeMap::new();
    for (id, text) in &carried {
        let same = store::export(themes, id).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) == serde_json::from_str(text).ok();
        now.insert(id.clone(), if same { id.clone() } else { store::import(themes, text).map_err(|e| e.to_string())? });
    }
    let have = |id: String| now.get(&id).cloned().or_else(|| (nightsky_theme::builtin(&id).is_some() || themes.join(&id).join(store::MANIFEST).is_file()).then_some(id));
    // Every key is said, so nothing of the look before is left mixed in.
    let mut look: Map<String, Value> = KEYS[..SHARED].iter().map(|k| (k.to_string(), Value::Null)).collect();
    look.insert("theme".into(), json!(word(&from.get("theme").cloned().unwrap_or_default()).and_then(have).ok_or("That vibe's theme isn't here")?));
    look.insert("colour_all".into(), json!(from.get("colour_all").and_then(Value::as_bool) == Some(true)));
    // Only what it means is taken: a word or an amount, never as it was written.
    look.insert("glass".into(), json!(from.get("glass").and_then(|v| serde_json::from_value::<Glass>(v.clone()).ok()).unwrap_or_default()));
    if let Some(colour) = from.get("colour").and_then(word).filter(|c| Source::read(c) != Source::Theme) {
        look.insert("colour".into(), json!(colour));
    }
    if let Some(style) = from.get("switcher").and_then(word).filter(|s| nightsky_theme::SwitchStyle::parse(s).is_some()) {
        look.insert("switcher".into(), json!(style));
    }
    if let Some(style) = from.get("start").and_then(word).filter(|s| nightsky_theme::StartStyle::parse(s).is_some()) {
        look.insert("start".into(), json!(style));
    }
    if let Some(form) = from.get("menu").and_then(word).filter(|s| nightsky_theme::MenuForm::parse(s).is_some()) {
        look.insert("menu".into(), json!(form));
    }
    let layers: Map<String, Value> = from
        .get("layers")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(layer, _)| nightsky_theme::look::LAYERS.iter().any(|(l, _)| l == layer))
        .filter_map(|(layer, id)| Some((layer.clone(), json!(word(id).and_then(have)?))))
        .collect();
    look.insert("layers".into(), Value::Object(layers));
    look.insert("sounds".into(), json!(word(&vibe["sounds"]).filter(|s| ["glass", "wood", "console"].contains(&s.as_str()))));
    Ok((word(&vibe["name"]).unwrap_or_else(|| "A vibe".into()), Value::Object(look)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> DocumentMut {
        text.parse().unwrap()
    }

    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("nightsky-look-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("themes")).unwrap();
            Self(dir)
        }
        fn themes(&self) -> PathBuf {
            self.0.join("themes")
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_change_touches_only_the_look_and_leaves_the_file_tidy() {
        let before = "# mine\n[appearance]\ntheme = \"washi\" # paper\npointers = false\n\n[sounds]\nvolume = 40\n";
        let mut d = doc(before);
        change(&mut d, &json!({ "colour": "wallpaper", "colour_all": true, "layers": { "motion": "sumi", "type": "" }, "glass": false, "sounds": "wood" })).unwrap();
        let text = d.to_string();
        let c = Config::parse(&text).unwrap();
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
        assert_eq!((c.appearance.colour.as_deref(), c.appearance.colour_all, c.appearance.layers.len(), c.sounds.pack.as_str()), (Some("wallpaper"), true, 1, "wood"));
        assert!(text.contains("[appearance.layers]") && text.contains("# paper") && !text.contains("glass"), "{text}");
        change(&mut d, &json!({ "colour": null, "colour_all": null, "layers": {}, "sounds": "" })).unwrap();
        assert_eq!(d.to_string(), before);
        assert!(change(&mut d, &json!({ "pointers": true })).is_err());
        assert!(change(&mut d, &json!({ "ui_scale": 200 })).is_err());
    }

    #[test]
    fn undo_walks_back_through_the_looks_to_the_first() {
        let t = Temp::new("undo");
        let history = History(t.0.join("look-history.json"));
        let first = "[appearance]\ntheme = \"washi\"\n\n[appearance.layers]\nmotion = \"sumi\"\n";
        let mut d = doc(first);
        for patch in [json!({ "theme": "bridge" }), json!({ "theme": "bridge" }), json!({ "layers": null, "mode": "sun", "sounds": "glass" })] {
            let before = snapshot(&d).unwrap();
            change(&mut d, &patch).unwrap();
            history.keep(before, &snapshot(&d).unwrap());
        }
        assert_eq!(history.looks().len(), 2, "the same look again is no step");
        history.back(&mut d).unwrap();
        let c = Config::parse(&d.to_string()).unwrap();
        assert_eq!((c.theme_id(), c.appearance.layers.len(), c.appearance.mode.clone(), c.sounds.pack.as_str()), ("bridge", 1, None, ""));
        history.back(&mut d).unwrap();
        assert_eq!(Config::parse(&d.to_string()).unwrap().look(), Config::parse(first).unwrap().look());
        assert!(history.back(&mut d).is_err());
        // One that was undone in the list of changes, or never saved, is no step back.
        let now = snapshot(&d).unwrap();
        change(&mut d, &json!({ "theme": "bridge" })).unwrap();
        history.keep(now.clone(), &snapshot(&d).unwrap());
        assert_eq!(history.before(&snapshot(&d).unwrap()).len(), 1);
        let mut d = doc(first);
        assert!(history.before(&now).is_empty() && history.back(&mut d).is_err());
        history.save(&[]);
        for i in 0..30 {
            history.keep(json!(i), &json!(i + 1));
        }
        assert_eq!((history.looks().len(), history.looks()[0].clone()), (MOST_UNDO, json!(10)));
    }

    #[test]
    fn this_window_draws_what_the_desktop_does() {
        let of = |text: &str, told: Value| {
            let look = Config::parse(text).unwrap().look();
            Now { mine: &[], told: &told, windows: Mode::Dark, accent: Some(0x2F6FD8), clear: true }.values(&look)
        };
        let base = of("", json!({}));
        assert_eq!(base, nightsky_theme::by_id("graphite").values().into_iter().collect());
        assert_ne!(of("[appearance]\ncolour = \"windows\"\n", json!({}))["signal"], base["signal"]);
        let all = of("[appearance]\ncolour = \"wallpaper\"\ncolour_all = true\n", json!({ "wallpaper": "#3E8E41" }));
        assert_eq!(all["panel"], nightsky_theme::hex(nightsky_theme::by_id("graphite").with_palette(0x3E8E41).panel));
        // Dark is dark in a theme that comes only light, and a font is everything's.
        let dusk = of("[appearance]\ntheme = \"dusk\"\nmode = \"dark\"\nfont = \"Outfit\"\n", json!({}));
        assert_eq!((dusk["panel"].clone(), dusk["font-ui"].as_str()), (nightsky_theme::hex(nightsky_theme::resolve_for("dusk", &[], Mode::Light).0.turned(Mode::Dark).panel), "Outfit"));
        let light = of("[appearance]\ntheme = \"washi\"\nmode = \"sun\"\n", json!({ "dark": false }));
        assert_ne!(light["panel"], of("[appearance]\ntheme = \"washi\"\n", json!({}))["panel"]);
    }

    #[test]
    fn a_part_keeps_the_look_there_was_when_everything_else_changes() {
        let mine: [Pack; 0] = [];
        for (text, told) in [
            ("[appearance]\ntheme = \"sortie\"\n", json!({})),
            ("[appearance]\ntheme = \"washi\"\ncolour = \"wallpaper\"\ncolour_all = true\nmode = \"wallpaper\"\n", json!({ "wallpaper": "#3E8E41", "wallpaper_dark": true })),
            ("[appearance]\ntheme = \"bridge\"\ncolour = \"windows\"\n[appearance.layers]\nmotion = \"sumi\"\n", json!({})),
            ("[appearance]\nglass = true\nmode = \"light\"\nfont = \"Outfit\"\n", json!({})),
        ] {
            let mut d = doc(text);
            let look = Config::parse(text).unwrap().look();
            let was = Now { mine: &mine, told: &told, windows: Mode::Dark, accent: Some(0x2F6FD8), clear: true };
            let before = was.values(&look);
            change(&mut d, &json!({ "parts": { "menu": was.kept(&look) } })).unwrap();
            change(&mut d, &json!({ "theme": "phosphor", "colour": "wallpaper", "colour_all": true, "layers": null, "glass": null, "font": null, "mode": "wallpaper" })).unwrap();
            let c = Config::parse(&d.to_string()).unwrap();
            assert!(c.ignored.is_empty(), "{:?}", c.ignored);
            // Another wallpaper, another accent, and light where it was dark.
            let told = json!({ "wallpaper": "#C03A2B", "wallpaper_dark": false });
            let now = Now { mine: &mine, told: &told, windows: Mode::Light, accent: Some(0xE0A000), clear: true };
            assert_eq!(now.own(&c.look())["menu"], before, "{text}");
            assert_ne!(now.values(&c.look()), before);
            // With the rest again, nothing of it is left in the file.
            change(&mut d, &json!({ "parts": {} })).unwrap();
            assert!(!d.to_string().contains("parts"), "{d}");
        }
    }

    const MINE: &str = r##"{"format":1,"id":"mine","name":"Mine","extends":"washi","tokens":{"signal":"#2F6FD8"}}"##;

    #[test]
    fn a_vibe_goes_out_and_comes_back_the_same_on_another_pc() {
        let (a, b) = (Temp::new("out"), Temp::new("in"));
        store::save(&a.themes(), "mine", MINE).unwrap();
        let d = doc("[appearance]\ntheme = \"mine\"\ncolour = \"#3E8E41\"\ncolour_all = true\nswitcher = \"rail\"\nmode = \"dark\"\npointers = false\n[appearance.layers]\nmotion = \"bridge\"\n[sounds]\npack = \"wood\"\n");
        let file = pack(&d, "Evening", &a.themes()).unwrap();
        assert!(!file.contains("pointers") && !file.contains("\"mode\"") && !file.contains(&a.0.display().to_string()));
        let (name, change_to) = unpack(&file, &b.themes()).unwrap();
        assert_eq!(name, "Evening");
        let mut there = doc("[appearance]\ntheme = \"bridge\"\nglass = true\nmode = \"light\"\n[appearance.layers]\ntype = \"sumi\"\n");
        change(&mut there, &change_to).unwrap();
        let c = Config::parse(&there.to_string()).unwrap();
        assert!(c.ignored.is_empty());
        assert_eq!((c.theme_id(), c.appearance.colour.as_deref(), c.appearance.switcher.as_deref(), c.sounds.pack.as_str()), ("mine", Some("#3E8E41"), Some("rail"), "wood"));
        assert_eq!((c.appearance.mode.as_deref(), c.appearance.see(), c.appearance.layers.len()), (Some("light"), None, 1));
        let drawn = |dir: &Path, look: &Appearance| Now { mine: &store::packs(dir), told: &json!({}), windows: Mode::Dark, accent: None, clear: true }.values(look);
        let look = Appearance { mode: None, ..c.look() };
        let was = Appearance { mode: None, ..Config::parse(&d.to_string()).unwrap().look() };
        assert_eq!(drawn(&b.themes(), &look), drawn(&a.themes(), &was));
        // Opened again, the theme you have is the one used; another by that name isn't.
        assert_eq!(unpack(&file, &b.themes()).unwrap().1["theme"], "mine");
        store::save(&b.themes(), "mine", &MINE.replace("2F6FD8", "8CFF3A")).unwrap();
        assert_eq!(unpack(&file, &b.themes()).unwrap().1["theme"], "mine-2");
    }

    #[test]
    fn a_vibe_brings_in_a_look_and_nothing_else() {
        let t = Temp::new("bad");
        for (text, why) in [
            ("hello", "isn't a vibe"),
            ("{}", "isn't a vibe"),
            (r#"{"nightsky_vibe":2,"look":{"theme":"washi"}}"#, "newer"),
            (r#"{"nightsky_vibe":1,"look":{"theme":"nowhere"}}"#, "isn't here"),
            (r#"{"nightsky_vibe":1,"look":{"theme":"..\\..\\x"}}"#, "isn't here"),
            (r#"{"nightsky_vibe":1,"look":{"theme":"washi"},"themes":[{"id":"../x","tokens":{}}]}"#, "no name"),
        ] {
            let e = unpack(text, &t.themes()).unwrap_err();
            assert!(e.contains(why), "{text}: {e}");
        }
        assert!(unpack(&" ".repeat(MOST_BYTES + 1), &t.themes()).unwrap_err().contains("too large"));
        assert_eq!(std::fs::read_dir(t.themes()).unwrap().count(), 0, "nothing of a bad one stays");
        let sly = r#"{"nightsky_vibe":1,"look":{"theme":"washi","run":"calc.exe","colour":"red; x","layers":{"motion":"nowhere","evil":"washi"},"start":"C:\\x.exe","pointers":false},"sounds":"C:\\a.wav","mods":["x"]}"#;
        let (_, look) = unpack(sly, &t.themes()).unwrap();
        assert_eq!(look, json!({ "theme": "washi", "glass": null, "colour": null, "colour_all": false, "layers": {}, "switcher": null, "start": null, "menu": null, "sounds": null }));
    }
}
