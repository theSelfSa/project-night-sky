//! A theme package's `theme.json`: what it may say and how it is checked. A
//! value that isn't valid is left out and listed; the rest of the theme works.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::catalog::{TOKENS, Theme};

pub const FORMAT: u64 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccentSource {
    /// The cover of what is playing.
    Cover,
    /// The wallpaper.
    Wallpaper,
}

/// Where the key colour comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Accent {
    /// What the tokens say.
    #[default]
    Own,
    /// Follows something on the PC.
    From(AccentSource),
}

/// One thing wrong with a theme, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub at: String,
    pub message: String,
    /// The theme can't be used at all.
    pub fatal: bool,
}

impl Problem {
    pub(crate) fn note(at: impl Into<String>, message: impl Into<String>) -> Self {
        Self { at: at.into(), message: message.into(), fatal: false }
    }
    pub(crate) fn fatal(at: impl Into<String>, message: impl Into<String>) -> Self {
        Self { at: at.into(), message: message.into(), fatal: true }
    }
}

/// A theme as written: only what it changes.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Pack {
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub extends: Option<String>,
    pub modes: Vec<Mode>,
    pub accent: Accent,
    /// Token field to raw value, for every mode.
    pub tokens: BTreeMap<String, String>,
    pub dark: BTreeMap<String, String>,
    pub light: BTreeMap<String, String>,
}

/// A folder's name can be a theme's id: lowercase letters, digits and dashes.
pub fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    (1..=64).contains(&id.len())
        && chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn read_tokens(value: Option<&Value>, at: &str, problems: &mut Vec<Problem>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(value) = value else { return out };
    let Some(map) = value.as_object() else {
        problems.push(Problem::note(at, "should be a list of values"));
        return out;
    };
    for (name, value) in map {
        let field = name.replace('-', "_");
        let place = format!("{at}.{name}");
        if !TOKENS.iter().any(|t| t.field == field) {
            problems.push(Problem::note(place, "isn't a theme value; left out"));
            continue;
        }
        let Some(raw) = text(value) else {
            problems.push(Problem::note(place, "should be text, a number or true/false; left out"));
            continue;
        };
        // "@name" follows another token, checked once everything is known.
        if let Some(target) = raw.strip_prefix('@') {
            if TOKENS.iter().any(|t| t.field == target.replace('-', "_")) {
                out.insert(field, format!("@{}", target.replace('-', "_")));
            } else {
                problems.push(Problem::note(place, format!("follows {target}, which isn't a theme value; left out")));
            }
            continue;
        }
        match Theme::check(&field, &raw) {
            Ok(()) => {
                out.insert(field, raw);
            }
            Err(why) => problems.push(Problem::note(place, format!("{why}; left out"))),
        }
    }
    out
}

/// Reads a `theme.json`. `folder` is the name of the folder it is in, which is
/// its id. Returns no pack only when it can't be used at all.
pub fn read_pack(json: &str, folder: &str) -> (Option<Pack>, Vec<Problem>) {
    let mut problems = Vec::new();
    let root: Value = match serde_json::from_str(json) {
        Ok(root) => root,
        Err(e) => return (None, vec![Problem::fatal(folder, format!("not valid JSON: {e}"))]),
    };
    let Some(map) = root.as_object() else {
        return (None, vec![Problem::fatal(folder, "should be one JSON object")]);
    };
    let format = map.get("format").and_then(Value::as_u64).unwrap_or(1);
    if format > FORMAT {
        return (None, vec![Problem::fatal("format", format!("made for a newer Project Night Sky (format {format})"))]);
    }
    if !valid_id(folder) {
        return (None, vec![Problem::fatal(folder, "a theme's folder uses lowercase letters, digits and dashes")]);
    }
    if let Some(id) = map.get("id").and_then(Value::as_str) {
        if id != folder {
            problems.push(Problem::note("id", format!("says \"{id}\" but its folder is \"{folder}\"; the folder wins")));
        }
    }
    let string = |key: &str| map.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let name = string("name");
    let mut modes = Vec::new();
    for mode in map.get("modes").and_then(Value::as_array).into_iter().flatten() {
        match mode.as_str() {
            Some("dark") => modes.push(Mode::Dark),
            Some("light") => modes.push(Mode::Light),
            _ => problems.push(Problem::note("modes", "has a mode that isn't dark or light; left out")),
        }
    }
    if modes.is_empty() {
        modes.push(Mode::Dark);
    }
    let accent = match map.get("accent").and_then(|a| a.get("from")).and_then(Value::as_str) {
        None | Some("theme") => Accent::Own,
        Some("cover") => Accent::From(AccentSource::Cover),
        Some("wallpaper") => Accent::From(AccentSource::Wallpaper),
        Some(other) => {
            problems.push(Problem::note("accent.from", format!("\"{other}\" isn't cover, wallpaper or theme; left out")));
            Accent::Own
        }
    };
    let tokens = read_tokens(map.get("tokens"), "tokens", &mut problems);
    let dark = read_tokens(map.get("dark").and_then(|m| m.get("tokens")), "dark.tokens", &mut problems);
    let light = read_tokens(map.get("light").and_then(|m| m.get("tokens")), "light.tokens", &mut problems);
    let pack = Pack {
        id: folder.to_string(),
        name: if name.is_empty() { folder.to_string() } else { name },
        author: string("author"),
        description: string("description"),
        extends: map.get("extends").and_then(Value::as_str).map(str::to_string),
        modes,
        accent,
        tokens,
        dark,
        light,
    };
    (Some(pack), problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_theme_reads() {
        let (pack, problems) = read_pack(r##"{"format":1,"name":"Plum","extends":"ghost","tokens":{"ink":"#FFFFFF","plate-ink":"@soft","grain":0.3,"kanji":false}}"##, "plum");
        let pack = pack.unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(pack.name, "Plum");
        assert_eq!(pack.tokens["ink"], "#FFFFFF");
        assert_eq!(pack.tokens["plate_ink"], "@soft");
        assert_eq!(pack.tokens["grain"], "0.3");
        assert_eq!(pack.tokens["kanji"], "false");
    }

    #[test]
    fn a_bad_value_is_left_out_and_the_rest_stands() {
        let (pack, problems) = read_pack(r##"{"tokens":{"ink":"red","soft":"#ABCDEF","nonsense":1,"dim":"@nothing"}}"##, "x");
        let pack = pack.unwrap();
        assert_eq!(pack.tokens.len(), 1);
        assert_eq!(problems.len(), 3);
        assert!(problems.iter().all(|p| !p.fatal));
        assert!(problems.iter().any(|p| p.at == "tokens.ink"));
    }

    #[test]
    fn what_cannot_be_read_says_why() {
        assert!(read_pack("not json", "x").0.is_none());
        assert!(read_pack("[]", "x").0.is_none());
        let (pack, problems) = read_pack(r#"{"format":99}"#, "x");
        assert!(pack.is_none() && problems[0].fatal);
        assert!(read_pack("{}", "Bad Name").0.is_none());
    }

    #[test]
    fn ids_are_folder_names() {
        assert!(valid_id("neo-tokyo") && valid_id("a1"));
        assert!(!valid_id("Neo") && !valid_id("-x") && !valid_id("") && !valid_id("a/b"));
    }
}
