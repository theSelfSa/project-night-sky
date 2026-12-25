//! Mods: the manifest (`mod.toml`), its settings schema, and checking the
//! values kept for it in `nightsky.toml`'s `[mods.<id>.settings]`.
//!
//! The daemon and Settings both read mods through this, so they agree on every
//! problem. A manifest is strict (an unknown key is an error: a typo there
//! would quietly drop a permission or a setting); stored values are forgiving
//! (a wrong one falls back to its default, with a note), since the user's file
//! must never stop a mod from loading.
//!
//! How mods work is in `docs/MODS.md`.

use std::fmt;

use serde::Serialize;
// Re-exported so the daemon and Settings read values as the same `toml::Value`.
pub use toml;
use toml::{Table, Value};

/// The Luau API level this Project Night Sky offers.
pub const API: i64 = 1;

/// The permission groups a mod may ask for, how the user is told, and whether
/// the grant sheet marks it as strong.
pub const PERMISSIONS: [(&str, &str, bool); 11] = [
    ("island", "Show notices, chips and live activities on the island", false),
    ("windows.read", "See which apps and windows are open, and their titles", false),
    ("windows.control", "Move, minimise, restore and close windows", false),
    ("media", "See what's playing", false),
    ("actions", "Run Project Night Sky actions (volume, media keys, desktops, the switcher…)", false),
    ("overlay", "Draw small panels on top of the screen", false),
    ("input.hotkeys", "Use keyboard shortcuts you set", false),
    ("input.dial", "See dial presses and turns", false),
    ("glass", "Ask Glass to change how apps you choose look", false),
    ("programs", "Open programs, files and web pages", true),
    ("input.send", "Press keys and type in any app, which is as strong as running programs", true),
];

const MOST_FIELDS: usize = 64;
const MOST_OPTIONS: usize = 32;

/// A `MAJOR.MINOR.PATCH` version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    pub fn parse(text: &str) -> Result<Self, String> {
        let parts: Vec<&str> = text.trim().split('.').collect();
        let number = |p: &str| p.parse::<u32>().ok().filter(|_| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
        match parts.as_slice() {
            [a, b, c] => match (number(a), number(b), number(c)) {
                (Some(a), Some(b), Some(c)) => Ok(Self(a, b, c)),
                _ => Err(format!("\"{text}\" is not a version like 1.2.0")),
            },
            _ => Err(format!("\"{text}\" is not a version like 1.2.0")),
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Compare {
    AtLeast,
    Above,
    AtMost,
    Below,
    Exactly,
}

/// The Project Night Sky versions a mod works with: comparators joined by commas, all of
/// which must hold. A bare version means "this or later".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Range(Vec<(Compare, Version)>);

impl Range {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut out = Vec::new();
        for part in text.split(',') {
            let part = part.trim();
            let (compare, rest) = [(">=", Compare::AtLeast), ("<=", Compare::AtMost), (">", Compare::Above), ("<", Compare::Below), ("=", Compare::Exactly)]
                .into_iter()
                .find_map(|(sign, c)| part.strip_prefix(sign).map(|rest| (c, rest)))
                .unwrap_or((Compare::AtLeast, part));
            out.push((compare, Version::parse(rest).map_err(|e| format!("in \"{text}\": {e}"))?));
        }
        Ok(Self(out))
    }

    pub fn allows(&self, v: Version) -> bool {
        self.0.iter().all(|&(c, at)| match c {
            Compare::AtLeast => v >= at,
            Compare::Above => v > at,
            Compare::AtMost => v <= at,
            Compare::Below => v < at,
            Compare::Exactly => v == at,
        })
    }
}

/// One `{ value, label }` of a choice.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

/// What a field holds, with what its type adds. Serialised as `type` plus
/// these keys, which is what Settings' schema form reads.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    Bool,
    Number { min: f64, max: f64, step: Option<f64>, unit: String, integer: bool },
    Choice { options: Vec<Choice> },
    Text { max_length: usize, multiline: bool, placeholder: String },
    Colour { alpha: bool },
    Hotkey { trigger: bool },
    AppList { max: usize },
    File { folder: bool, extensions: Vec<String> },
    Heading,
}

/// When a field shows: exactly one of `equals`, `in` and `not`, about an
/// earlier field's value.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ShowIf {
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub equals: Option<Value>,
    #[serde(rename = "in", skip_serializing_if = "Option::is_none")]
    pub any: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not: Option<Value>,
}

/// One setting of a mod.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Field {
    pub key: String,
    pub label: String,
    pub help: String,
    #[serde(flatten)]
    pub kind: Kind,
    /// The default, checked; none for a heading.
    pub default: Option<Value>,
    pub show_if: Option<ShowIf>,
}

/// A mod's `mod.toml`, checked.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    /// As written, for "Made for Project Night Sky …".
    pub nightsky: String,
    #[serde(skip)]
    pub range: Range,
    pub api: i64,
    pub permissions: Vec<String>,
    pub memory_mb: i64,
    pub homepage: String,
    pub settings: Vec<Field>,
}

/// A mod's settings with every default filled in, and what was wrong with
/// what was stored (each fell back or was brought into range).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Values {
    pub values: Table,
    pub notes: Vec<String>,
}

/// Whether a mod id is one a folder may be named: 3 to 40 of `a-z`, `0-9`
/// and `-`, from a letter, not ending in `-`, and not Project Night Sky's own.
pub fn valid_id(id: &str) -> bool {
    (3..=40).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && !id.ends_with('-')
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with("nightsky")
}

fn valid_key(key: &str) -> bool {
    (1..=40).contains(&key.len()) && key.starts_with(|c: char| c.is_ascii_lowercase()) && key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Words, one line, `1..=most` characters.
fn line(text: &str, most: usize) -> bool {
    let n = text.chars().count();
    (1..=most).contains(&n) && !text.contains(['\n', '\r'])
}

/// Reads a manifest's keys, collecting every problem rather than stopping at the first.
struct Reader<'a> {
    table: &'a Table,
    at: String,
    problems: &'a mut Vec<String>,
}

impl Reader<'_> {
    fn bad(&mut self, key: &str, why: impl fmt::Display) {
        let at = if self.at.is_empty() { key.to_string() } else { format!("{}.{key}", self.at) };
        self.problems.push(format!("{at}: {why}"));
    }

    fn only(&mut self, allowed: &[&str]) {
        let unknown: Vec<String> = self.table.keys().filter(|k| !allowed.contains(&k.as_str())).cloned().collect();
        for key in unknown {
            self.bad(&key, format!("not a key here (it takes {})", allowed.join(", ")));
        }
    }

    fn text(&mut self, key: &str, required: bool) -> Option<String> {
        match self.table.get(key) {
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => {
                self.bad(key, "is text");
                None
            }
            None if required => {
                self.bad(key, "is missing");
                None
            }
            None => None,
        }
    }

    fn int(&mut self, key: &str) -> Option<i64> {
        match self.table.get(key) {
            Some(Value::Integer(n)) => Some(*n),
            Some(_) => {
                self.bad(key, "is a whole number");
                None
            }
            None => None,
        }
    }

    fn float(&mut self, key: &str) -> Option<f64> {
        match self.table.get(key) {
            Some(Value::Integer(n)) => Some(*n as f64),
            Some(Value::Float(n)) if n.is_finite() => Some(*n),
            Some(_) => {
                self.bad(key, "is a number");
                None
            }
            None => None,
        }
    }

    fn flag(&mut self, key: &str) -> bool {
        match self.table.get(key) {
            Some(Value::Boolean(b)) => *b,
            Some(_) => {
                self.bad(key, "is true or false");
                false
            }
            None => false,
        }
    }

    fn texts(&mut self, key: &str) -> Vec<String> {
        match self.table.get(key) {
            Some(Value::Array(items)) if items.iter().all(Value::is_str) => items.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
            Some(_) => {
                self.bad(key, "is a list of text");
                Vec::new()
            }
            None => Vec::new(),
        }
    }
}

impl Manifest {
    /// Reads `mod.toml`, found in the folder named `folder`. Every problem is
    /// returned, each with the key it's about.
    pub fn parse(text: &str, folder: &str) -> Result<Self, Vec<String>> {
        let table: Table = text.parse().map_err(|e: toml::de::Error| vec![e.message().to_string()])?;
        let mut problems = Vec::new();
        let mut r = Reader { table: &table, at: String::new(), problems: &mut problems };
        r.only(&["id", "name", "version", "author", "description", "nightsky", "api", "permissions", "memory_mb", "homepage", "settings"]);

        let id = r.text("id", true).unwrap_or_default();
        if !id.is_empty() && !valid_id(&id) {
            r.bad("id", "is 3 to 40 of a-z, 0-9 and -, from a letter, and not starting \"nightsky\"");
        } else if !id.is_empty() && id != folder {
            r.bad("id", format!("is \"{id}\" but the folder is \"{folder}\": they must match"));
        }
        let name = r.text("name", true).unwrap_or_default();
        if r.table.contains_key("name") && !line(&name, 40) {
            r.bad("name", "is 1 to 40 characters on one line");
        }
        let version = r.text("version", true).unwrap_or_default();
        if r.table.contains_key("version")
            && let Err(e) = Version::parse(&version)
        {
            r.bad("version", e);
        }
        let author = r.text("author", true).unwrap_or_default();
        if r.table.contains_key("author") && !line(&author, 60) {
            r.bad("author", "is 1 to 60 characters on one line");
        }
        let description = r.text("description", false).unwrap_or_default();
        if description.chars().count() > 300 {
            r.bad("description", "is at most 300 characters");
        }
        let nightsky = r.text("nightsky", true).unwrap_or_default();
        let range = match Range::parse(&nightsky) {
            Ok(range) => range,
            Err(e) => {
                if r.table.contains_key("nightsky") {
                    r.bad("nightsky", e);
                }
                Range(Vec::new())
            }
        };
        let api = match r.int("api") {
            Some(n) if n >= 1 => n,
            Some(_) => {
                r.bad("api", "is 1 or more");
                0
            }
            None => {
                if !r.table.contains_key("api") {
                    r.bad("api", "is missing");
                }
                0
            }
        };
        let mut permissions = r.texts("permissions");
        for p in &permissions {
            if !PERMISSIONS.iter().any(|(name, ..)| name == p) {
                let all: Vec<&str> = PERMISSIONS.iter().map(|(n, ..)| *n).collect();
                r.bad("permissions", format!("no permission \"{p}\" ({})", all.join(", ")));
            }
        }
        permissions.dedup();
        let memory_mb = match r.int("memory_mb") {
            Some(n) if (1..=64).contains(&n) => n,
            Some(_) => {
                r.bad("memory_mb", "is 1 to 64");
                16
            }
            None => 16,
        };
        let homepage = r.text("homepage", false).unwrap_or_default();
        if !homepage.is_empty() && !homepage.starts_with("https://") {
            r.bad("homepage", "starts with https://");
        }

        let settings = match table.get("settings") {
            None => Vec::new(),
            Some(Value::Array(items)) => fields(items, &mut problems),
            Some(_) => {
                problems.push("settings: is a list of [[settings]] tables".into());
                Vec::new()
            }
        };
        if problems.is_empty() {
            Ok(Self { id, name, version, author, description, nightsky, range, api, permissions, memory_mb, homepage, settings })
        } else {
            Err(problems)
        }
    }

    /// Whether this Project Night Sky (its version, and its API level) can run the mod,
    /// or what to tell the user.
    pub fn compatible(&self, nightsky: Version) -> Result<(), String> {
        if self.api > API {
            return Err(format!("needs a newer Project Night Sky (Luau API {}; this one has {API})", self.api));
        }
        if !self.range.allows(nightsky) {
            return Err(format!("made for Project Night Sky {} (this is {nightsky})", self.nightsky));
        }
        Ok(())
    }

    pub fn field(&self, key: &str) -> Option<&Field> {
        self.settings.iter().find(|f| f.key == key && f.kind != Kind::Heading)
    }

    /// Every setting, from what's stored with the defaults filled in. A value
    /// that's wrong falls back to its default, a number out of range is
    /// brought into it, and a key the mod doesn't have is left out; each is noted.
    pub fn values(&self, stored: Option<&Table>) -> Values {
        let mut out = Values::default();
        for field in &self.settings {
            let Some(default) = &field.default else { continue };
            let value = match stored.and_then(|s| s.get(&field.key)) {
                None => default.clone(),
                Some(v) => match check(&field.kind, v) {
                    Ok((v, None)) => v,
                    Ok((v, Some(note))) => {
                        out.notes.push(format!("{}: {note}", field.key));
                        v
                    }
                    Err(why) => {
                        out.notes.push(format!("{}: {why}; the default is used", field.key));
                        default.clone()
                    }
                },
            };
            out.values.insert(field.key.clone(), value);
        }
        if let Some(stored) = stored {
            for key in stored.keys().filter(|k| self.field(k).is_none()) {
                out.notes.push(format!("{key}: not a setting of this mod"));
            }
        }
        out
    }

    /// One value about to be saved: what to save (a number may be brought
    /// into range, with a note), or why it can't be.
    pub fn check_value(&self, key: &str, value: &Value) -> Result<(Value, Option<String>), String> {
        let field = self.field(key).ok_or_else(|| format!("{} has no setting \"{key}\"", self.name))?;
        check(&field.kind, value)
    }

    /// Whether a field shows, given the values (as `values` gives them). One
    /// whose show-if field is hidden is hidden too.
    pub fn visible(&self, key: &str, values: &Table) -> bool {
        let Some(field) = self.settings.iter().find(|f| f.key == key) else { return false };
        let Some(rule) = &field.show_if else { return true };
        if !self.visible(&rule.key, values) {
            return false;
        }
        let Some(value) = values.get(&rule.key).or_else(|| self.field(&rule.key).and_then(|f| f.default.as_ref())) else { return false };
        if let Some(x) = &rule.equals {
            same(value, x)
        } else if let Some(list) = &rule.any {
            list.iter().any(|x| same(value, x))
        } else if let Some(x) = &rule.not {
            !same(value, x)
        } else {
            true
        }
    }
}

/// Numbers compare as numbers (600 is 600.0); everything else as written.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Integer(_) | Value::Float(_), Value::Integer(_) | Value::Float(_)) => as_number(a) == as_number(b),
        _ => a == b,
    }
}

fn as_number(v: &Value) -> Option<f64> {
    match v {
        Value::Integer(n) => Some(*n as f64),
        Value::Float(n) if n.is_finite() => Some(*n),
        _ => None,
    }
}

fn fields(items: &[Value], problems: &mut Vec<String>) -> Vec<Field> {
    if items.len() > MOST_FIELDS {
        problems.push(format!("settings: at most {MOST_FIELDS} fields"));
    }
    let mut out: Vec<Field> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let Value::Table(table) = item else {
            problems.push(format!("settings[{i}]: is a table"));
            continue;
        };
        let key_name = table.get("key").and_then(Value::as_str).unwrap_or_default().to_string();
        let at = if key_name.is_empty() { format!("settings[{i}]") } else { format!("settings.{key_name}") };
        let mut r = Reader { table, at, problems: &mut *problems };
        if let Some(field) = field(&mut r, &out) {
            if out.iter().any(|f| f.key == field.key) {
                r.bad("key", format!("\"{}\" is used twice", field.key));
            } else {
                out.push(field);
            }
        }
    }
    out
}

const COMMON: [&str; 6] = ["key", "type", "label", "help", "default", "show_if"];

fn field(r: &mut Reader, earlier: &[Field]) -> Option<Field> {
    let key = r.text("key", true)?;
    if !valid_key(&key) {
        r.bad("key", "is 1 to 40 of a-z, 0-9 and _, from a letter");
    }
    let label = r.text("label", true).unwrap_or_default();
    if r.table.contains_key("label") && !line(&label, 60) {
        r.bad("label", "is 1 to 60 characters on one line");
    }
    let help = r.text("help", false).unwrap_or_default();
    if help.chars().count() > 300 {
        r.bad("help", "is at most 300 characters");
    }
    let kind_name = r.text("type", true)?;
    let extra = |r: &mut Reader, keys: &[&str]| {
        let allowed: Vec<&str> = COMMON.iter().chain(keys).copied().collect();
        r.only(&allowed);
    };
    let kind = match kind_name.as_str() {
        "bool" => {
            extra(r, &[]);
            Kind::Bool
        }
        "number" => {
            extra(r, &["min", "max", "step", "unit", "integer"]);
            let (min, max) = (r.float("min"), r.float("max"));
            if min.is_none() || max.is_none() {
                r.bad("min", "a number needs both min and max");
            }
            let (min, max) = (min.unwrap_or(0.0), max.unwrap_or(0.0));
            if min > max {
                r.bad("max", "is at least min");
            }
            let step = r.float("step");
            if step.is_some_and(|s| s <= 0.0) {
                r.bad("step", "is more than 0");
            }
            let unit = r.text("unit", false).unwrap_or_default();
            if unit.chars().count() > 8 {
                r.bad("unit", "is at most 8 characters");
            }
            Kind::Number { min, max, step, unit, integer: r.flag("integer") }
        }
        "choice" => {
            extra(r, &["options"]);
            let mut options = Vec::new();
            match r.table.get("options") {
                Some(Value::Array(list)) => {
                    for o in list {
                        let (value, label) = match o {
                            Value::Table(t) if t.len() == 2 => (t.get("value").and_then(Value::as_str), t.get("label").and_then(Value::as_str)),
                            _ => (None, None),
                        };
                        match (value, label) {
                            (Some(v), Some(l)) if !v.is_empty() && v.len() <= 40 && v.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-') && line(l, 60) => {
                                if options.iter().any(|c: &Choice| c.value == v) {
                                    r.bad("options", format!("\"{v}\" is there twice"));
                                }
                                options.push(Choice { value: v.into(), label: l.into() });
                            }
                            _ => r.bad("options", "each is { value = \"a-z0-9_-\", label = \"words\" }"),
                        }
                    }
                }
                _ => r.bad("options", "is a list of { value, label }"),
            }
            if !(2..=MOST_OPTIONS).contains(&options.len()) {
                r.bad("options", format!("has 2 to {MOST_OPTIONS}"));
            }
            Kind::Choice { options }
        }
        "text" => {
            extra(r, &["max_length", "multiline", "placeholder"]);
            let max_length = match r.int("max_length") {
                Some(n) if (1..=2000).contains(&n) => n as usize,
                Some(_) => {
                    r.bad("max_length", "is 1 to 2000");
                    200
                }
                None => 200,
            };
            let multiline = r.flag("multiline");
            Kind::Text { max_length, multiline, placeholder: r.text("placeholder", false).unwrap_or_default() }
        }
        "colour" | "color" => {
            extra(r, &["alpha"]);
            Kind::Colour { alpha: r.flag("alpha") }
        }
        "hotkey" => {
            extra(r, &["trigger"]);
            let trigger = if r.table.contains_key("trigger") { r.flag("trigger") } else { true };
            Kind::Hotkey { trigger }
        }
        "app_list" => {
            extra(r, &["max"]);
            let max = match r.int("max") {
                Some(n) if (1..=200).contains(&n) => n as usize,
                Some(_) => {
                    r.bad("max", "is 1 to 200");
                    50
                }
                None => 50,
            };
            Kind::AppList { max }
        }
        "file" => {
            extra(r, &["folder", "extensions"]);
            let extensions: Vec<String> = r.texts("extensions").iter().map(|e| e.trim_start_matches('.').to_ascii_lowercase()).collect();
            if extensions.iter().any(|e| e.is_empty() || !e.bytes().all(|b| b.is_ascii_alphanumeric())) {
                r.bad("extensions", "are like \"png\"");
            }
            Kind::File { folder: r.flag("folder"), extensions }
        }
        "heading" => {
            r.only(&["key", "type", "label", "help"]);
            Kind::Heading
        }
        other => {
            r.bad("type", format!("no type \"{other}\" (bool, number, choice, text, colour, hotkey, app_list, file, heading)"));
            return None;
        }
    };

    let default = if kind == Kind::Heading {
        None
    } else {
        Some(match r.table.get("default") {
            None => empty(&kind),
            Some(v) => match check(&kind, v) {
                Ok((v, None)) => v,
                Ok((_, Some(note))) => {
                    r.bad("default", note);
                    empty(&kind)
                }
                Err(why) => {
                    r.bad("default", why);
                    empty(&kind)
                }
            },
        })
    };

    let show_if = match r.table.get("show_if") {
        None => None,
        Some(Value::Table(rule)) => show_if(r, rule, earlier),
        Some(_) => {
            r.bad("show_if", "is { key = \"…\", equals = … } (or in, or not)");
            None
        }
    };
    Some(Field { key, label, help, kind, default, show_if })
}

fn show_if(r: &mut Reader, rule: &Table, earlier: &[Field]) -> Option<ShowIf> {
    let key = rule.get("key").and_then(Value::as_str).unwrap_or_default().to_string();
    let Some(target) = earlier.iter().find(|f| f.key == key && f.kind != Kind::Heading) else {
        r.bad("show_if", format!("key \"{key}\" isn't a field above this one"));
        return None;
    };
    if !matches!(target.kind, Kind::Bool | Kind::Choice { .. } | Kind::Number { .. }) {
        r.bad("show_if", format!("\"{key}\" is a {}, and show_if looks only at bool, choice and number fields", kind_name(&target.kind)));
        return None;
    }
    let tests: Vec<&str> = ["equals", "in", "not"].into_iter().filter(|t| rule.contains_key(*t)).collect();
    if tests.len() != 1 || rule.keys().any(|k| !["key", "equals", "in", "not"].contains(&k.as_str())) {
        r.bad("show_if", "has key and exactly one of equals, in and not");
        return None;
    }
    let fits = |v: &Value| matches!(check(&target.kind, v), Ok((_, None)));
    let mut out = ShowIf { key, equals: None, any: None, not: None };
    match tests[0] {
        "equals" => out.equals = rule.get("equals").cloned(),
        "not" => out.not = rule.get("not").cloned(),
        _ => match rule.get("in") {
            Some(Value::Array(list)) if !list.is_empty() => out.any = Some(list.clone()),
            _ => {
                r.bad("show_if", "in is a list of values");
                return None;
            }
        },
    }
    let values: Vec<&Value> = out.equals.iter().chain(out.not.iter()).chain(out.any.iter().flatten()).collect();
    if let Some(bad) = values.into_iter().find(|v| !fits(v)) {
        r.bad("show_if", format!("{} can't be a value of \"{}\"", shown(bad), out.key));
        return None;
    }
    Some(out)
}

/// A value as a manifest writes it.
fn shown(v: &Value) -> String {
    match v {
        Value::String(s) => format!("\"{s}\""),
        Value::Integer(n) => n.to_string(),
        Value::Float(n) => n.to_string(),
        Value::Boolean(b) => b.to_string(),
        other => format!("{other:?}"),
    }
}

fn kind_name(kind: &Kind) -> &'static str {
    match kind {
        Kind::Bool => "bool",
        Kind::Number { .. } => "number",
        Kind::Choice { .. } => "choice",
        Kind::Text { .. } => "text",
        Kind::Colour { .. } => "colour",
        Kind::Hotkey { .. } => "hotkey",
        Kind::AppList { .. } => "app_list",
        Kind::File { .. } => "file",
        Kind::Heading => "heading",
    }
}

/// What a field is when its default isn't given.
fn empty(kind: &Kind) -> Value {
    match kind {
        Kind::Bool => Value::Boolean(false),
        Kind::Number { min, integer, .. } => {
            if *integer {
                Value::Integer(min.round() as i64)
            } else {
                Value::Float(*min)
            }
        }
        Kind::Choice { options } => Value::String(options.first().map(|o| o.value.clone()).unwrap_or_default()),
        Kind::Colour { .. } => Value::String("#000000".into()),
        Kind::AppList { .. } => Value::Array(Vec::new()),
        Kind::Text { .. } | Kind::Hotkey { .. } | Kind::File { .. } | Kind::Heading => Value::String(String::new()),
    }
}

/// Whether a value fits a field: the value to keep (tidied: a colour in
/// capitals, a key combination in small letters, an app list without
/// repeats), with a note when it was changed to fit; or why it doesn't.
pub fn check(kind: &Kind, v: &Value) -> Result<(Value, Option<String>), String> {
    let text = || v.as_str().ok_or_else(|| "is text".to_string());
    match kind {
        Kind::Bool => v.as_bool().map(|b| (Value::Boolean(b), None)).ok_or_else(|| "is true or false".into()),
        Kind::Number { min, max, integer, .. } => {
            let n = as_number(v).ok_or("is a number")?;
            let kept = n.clamp(*min, *max);
            let note = (kept != n).then(|| format!("{n} is outside {min} to {max}, so {kept} is used"));
            let out = if *integer {
                Value::Integer(kept.round() as i64)
            } else if let (Value::Integer(_), true) = (v, kept == n) {
                v.clone()
            } else {
                Value::Float(kept)
            };
            Ok((out, note))
        }
        Kind::Choice { options } => {
            let s = text()?;
            if options.iter().any(|o| o.value == s) {
                Ok((v.clone(), None))
            } else {
                Err(format!("\"{s}\" isn't one of {}", options.iter().map(|o| o.value.as_str()).collect::<Vec<_>>().join(", ")))
            }
        }
        Kind::Text { max_length, multiline, .. } => {
            let s = text()?;
            if !multiline && s.contains(['\n', '\r']) {
                return Err("is one line".into());
            }
            if s.chars().count() > *max_length {
                let cut: String = s.chars().take(*max_length).collect();
                return Ok((Value::String(cut), Some(format!("is cut to {max_length} characters"))));
            }
            Ok((v.clone(), None))
        }
        Kind::Colour { alpha } => {
            let s = text()?;
            let hex = s.strip_prefix('#').filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit())).unwrap_or("");
            match hex.len() {
                6 => Ok((Value::String(format!("#{}", hex.to_ascii_uppercase())), None)),
                8 if *alpha => Ok((Value::String(format!("#{}", hex.to_ascii_uppercase())), None)),
                8 => Err(format!("\"{s}\" has see-through (#RRGGBBAA), which this colour doesn't take: use #RRGGBB")),
                _ => Err(format!("\"{s}\" isn't a colour like #3A2323{}", if *alpha { " or #3A2323C0" } else { "" })),
            }
        }
        Kind::Hotkey { .. } => {
            let s = text()?.trim().to_ascii_lowercase();
            if s.is_empty() {
                return Ok((Value::String(s), None));
            }
            let keys = crate::keys::parse_combo(&s)?;
            const MODIFIERS: [u16; 4] = [0xA2, 0xA0, 0xA4, 0x5B];
            let modified = keys.iter().any(|k| MODIFIERS.contains(k));
            let high_f = keys.len() == 1 && (0x7C..=0x87).contains(&keys[0]);
            if !(modified || high_f) || keys.iter().all(|k| MODIFIERS.contains(k)) {
                return Err(format!("\"{s}\" needs Ctrl, Alt, Shift or Win with a key (or F13 to F24 alone)"));
            }
            Ok((Value::String(s), None))
        }
        Kind::AppList { max } => {
            let Value::Array(items) = v else { return Err("is a list of program names, like [\"code.exe\"]".into()) };
            let mut out: Vec<String> = Vec::new();
            for item in items {
                let name = item.as_str().ok_or("is a list of program names, like [\"code.exe\"]")?.trim();
                if !name.to_ascii_lowercase().ends_with(".exe") || name.len() <= 4 || name.contains(['\\', '/', ':']) {
                    return Err(format!("\"{name}\" isn't a program's file name, like code.exe"));
                }
                if !out.iter().any(|o| o.eq_ignore_ascii_case(name)) {
                    out.push(name.to_string());
                }
            }
            if out.len() > *max {
                return Err(format!("has {} apps; at most {max}", out.len()));
            }
            let note = (out.len() != items.len()).then(|| "an app listed twice is kept once".to_string());
            Ok((Value::Array(out.into_iter().map(Value::String).collect()), note))
        }
        Kind::File { folder, extensions } => {
            let s = text()?;
            if s.is_empty() {
                return Ok((v.clone(), None));
            }
            let b = s.as_bytes();
            let absolute = s.starts_with("\\\\") || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'));
            if !absolute || s.contains(['\n', '\r', '<', '>', '|', '"', '?', '*']) {
                return Err(format!("\"{s}\" isn't a full path, like C:\\Pictures\\a.png"));
            }
            if !folder && !extensions.is_empty() {
                let ext = s.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
                if !extensions.contains(&ext) {
                    return Err(format!("\"{s}\" isn't one of .{}", extensions.join(", .")));
                }
            }
            Ok((v.clone(), None))
        }
        Kind::Heading => Err("a heading holds no value".into()),
    }
}

/// The only files read from a mod's folder or taken from an import.
pub const FILE_KINDS: [&str; 5] = ["toml", "luau", "md", "png", "txt"];
/// The most one file of a mod may hold, and the whole folder.
pub const MOST_FILE_BYTES: u64 = 1 << 20;
pub const MOST_FOLDER_BYTES: u64 = 4 << 20;
/// The most files a mod may have, and how deep its folders may go.
pub const MOST_FILES: usize = 256;
const MOST_DEPTH: usize = 4;

/// A path inside a mod's folder, as a zip names it or `require` asks for it,
/// checked and written with `/`: relative, no `..` or `.`, no drive, root or
/// stream (`:`), no hidden or device names (`con`, `nul`, `com1`…), parts of
/// `A-Z a-z 0-9 _ - .` only, at most four deep, and one of [`FILE_KINDS`].
pub fn inner_path(path: &str) -> Result<String, String> {
    let bad = |why: &str| Err(format!("\"{path}\" {why}"));
    let p = path.replace('\\', "/");
    if p.is_empty() || p.starts_with('/') || p.contains(':') {
        return bad("isn't a path inside the mod's folder");
    }
    let parts: Vec<&str> = p.split('/').collect();
    if parts.len() > MOST_DEPTH {
        return bad("is more than four folders deep");
    }
    for part in &parts {
        if part.is_empty() || *part == "." || *part == ".." {
            return bad("isn't a path inside the mod's folder");
        }
        if part.starts_with('.') || part.ends_with('.') || part.ends_with(' ') {
            return bad("has a hidden or unfinished name");
        }
        if !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.') {
            return bad("has a name with letters other than A-Z, 0-9, _ - and .");
        }
        let stem = part.split('.').next().unwrap_or_default().to_ascii_lowercase();
        let device = ["con", "prn", "aux", "nul"].contains(&stem.as_str()) || ((stem.starts_with("com") || stem.starts_with("lpt")) && stem.len() == 4 && stem.as_bytes()[3].is_ascii_digit());
        if device {
            return bad("is a name Windows keeps for a device");
        }
    }
    let ext = parts.last().and_then(|name| name.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if !FILE_KINDS.contains(&ext.as_str()) {
        return bad(&format!("isn't one of the files a mod may have (.{})", FILE_KINDS.join(", .")));
    }
    Ok(p)
}

/// A mod's files, before they're imported: every path checked, each file and
/// the whole within the limits, no name twice (Windows' names ignore case),
/// and `mod.toml` and `main.luau` there. `strict` (a zip) refuses a file of
/// another kind; a folder's are left behind, as Project Night Sky never reads them.
/// Gives the files to copy, as `(path, size)`, or every problem found.
pub fn check_files(files: &[(String, u64)], strict: bool) -> Result<Vec<(String, u64)>, Vec<String>> {
    let (mut kept, mut problems): (Vec<(String, u64)>, Vec<String>) = (Vec::new(), Vec::new());
    for (path, size) in files {
        match inner_path(path) {
            Ok(p) => {
                if *size > MOST_FILE_BYTES {
                    problems.push(format!("{p} is over 1 MB"));
                } else if kept.iter().any(|(k, _)| k.eq_ignore_ascii_case(&p)) {
                    problems.push(format!("{p} is there twice"));
                } else {
                    kept.push((p, *size));
                }
            }
            Err(e) if strict || !e.contains("isn't one of the files") => problems.push(e),
            Err(_) => {}
        }
    }
    if kept.len() > MOST_FILES {
        problems.push(format!("{} files; a mod has at most {MOST_FILES}", kept.len()));
    }
    if kept.iter().map(|(_, s)| s).sum::<u64>() > MOST_FOLDER_BYTES {
        problems.push("more than 4 MB in all".into());
    }
    for needed in ["mod.toml", "main.luau"] {
        if !kept.iter().any(|(p, _)| p == needed) {
            problems.push(format!("no {needed} at the top of the mod"));
        }
    }
    if problems.is_empty() { Ok(kept) } else { Err(problems) }
}

/// The permission a mod needs for `nightsky.run(action)`: `programs` to start a
/// program, open a file or page, run a script, press another live activity's
/// button or put the PC to sleep, sign out or shut down; `input.send` to press
/// keys or type; `actions` for the rest. A mod's own commands are its own; no
/// mod runs another's.
pub fn action_needs(action: &str, own_id: &str) -> Result<&'static str, String> {
    let (kind, arg) = action.trim().split_once(':').unwrap_or((action.trim(), ""));
    Ok(match kind {
        "exec" | "run" | "launch" | "open" | "script" | "activity" | "system" => "programs",
        "keys" | "text" => "input.send",
        "mod" if arg.split(':').next() == Some(own_id) => "actions",
        "mod" => return Err("a mod can't run another mod's commands".into()),
        _ => "actions",
    })
}

/// One of Project Night Sky's own features, listed with the mods on the Mods page: its
/// on and off are the setting on its own page, not a copy of it.
#[derive(Clone, Copy, Debug)]
pub struct Builtin {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    /// Where its own settings are, as `nightsky-settings --page` takes it.
    pub page: &'static str,
    /// The Windhawk mods it stands in for (`windhawk::KNOWN`), for search.
    pub windhawk: &'static str,
    /// The settings its switch turns, each with its value when on and off.
    pub keys: &'static [(&'static str, Flip)],
}

/// How one setting is turned on and off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flip {
    Bool,
    /// Text that is `off` when off; on, it goes back to `on` (its default),
    /// unless it was already on some other way (Scale, not Genie).
    Text { on: &'static str, off: &'static str },
    /// A number that is `off` when off, `on` (its default) when turned on.
    Number { on: i64, off: i64 },
}

/// The features from phases B–H, Start and the Win key, in the order the
/// Mods page lists them.
pub const BUILTINS: [Builtin; 9] = [
    Builtin {
        id: "nightsky-window-motion",
        name: "Window motion",
        about: "Windows fly into the dock, dissolve as they close, rise as they open and morph as they maximize.",
        page: "windows/effects#builtin.effects",
        windhawk: "windows-animations",
        keys: &[
            ("motion.minimize", Flip::Text { on: "genie", off: "off" }),
            ("motion.close", Flip::Text { on: "dissolve", off: "off" }),
            ("motion.open", Flip::Text { on: "rise", off: "off" }),
            ("motion.morph", Flip::Text { on: "morph", off: "off" }),
        ],
    },
    Builtin {
        id: "nightsky-arrangement",
        name: "Snapping",
        about: "A window let go near an edge you can see goes to it, with an outline while you drag.",
        page: "windows/snapping#builtin.snapping",
        windhawk: "slick-window-arrangement",
        keys: &[("motion.snap", Flip::Number { on: 25, off: 0 })],
    },
    Builtin {
        id: "nightsky-dock",
        name: "Dock",
        about: "Project Night Sky's dock in place of the Windows taskbar, which hides.",
        page: "dock#island.dock",
        windhawk: "windows-11-taskbar-styler taskbar-auto-hide-when-maximized taskbar-autohide-better taskbar-button-click taskbar-dock-animation taskbar-icon-size",
        keys: &[("island.dock", Flip::Bool)],
    },
    Builtin {
        id: "nightsky-panels",
        name: "Quick Settings and the clock's panel",
        about: "Win+A opens Project Night Sky's Quick Settings and Win+N the calendar and notifications, over the dock.",
        page: "keys/windows#builtin.panels",
        windhawk: "windows-11-notification-center-styler shell-flyout-positions",
        keys: &[("start.win_a", Flip::Bool), ("start.win_n", Flip::Bool)],
    },
    Builtin {
        id: "nightsky-switcher",
        name: "Alt+Tab",
        about: "Project Night Sky's own switcher, with Flip 3D and the other styles, in place of Windows' Alt+Tab.",
        page: "windows/alt-tab#island.switcher",
        windhawk: "alt-tab-flip-3d",
        keys: &[("island.switcher", Flip::Bool)],
    },
    Builtin {
        id: "nightsky-island",
        name: "Island",
        about: "The pill at the top of the screen: what's playing, live activities, chips and notices.",
        page: "island#island.enabled",
        windhawk: "dynamic-island-for-windows",
        keys: &[("island.enabled", Flip::Bool)],
    },
    Builtin {
        id: "nightsky-glass",
        name: "Glass",
        about: "Other apps' windows see-through, with acrylic or mica, for the apps you choose.",
        page: "windows/glass#glass.on",
        windhawk: "translucent-windows",
        keys: &[("glass.on", Flip::Bool)],
    },
    Builtin {
        id: "nightsky-start",
        name: "Start",
        about: "The dock's Start button opens Project Night Sky's Start, with search, in place of Windows' Start menu.",
        page: "start#start.button",
        windhawk: "windows-11-start-menu-styler",
        keys: &[("start.button", Flip::Text { on: "nightsky", off: "windows" })],
    },
    Builtin {
        id: "nightsky-win-key",
        name: "Win key",
        about: "The Win key alone opens Project Night Sky's Start, and Win+S opens it ready to search.",
        page: "keys/windows#start.win_key",
        windhawk: "windows-11-start-menu-styler",
        keys: &[("start.win_key", Flip::Bool)],
    },
];

/// What a built-in's setting is now, as `nightsky.toml` would hold it.
fn builtin_value(path: &str, c: &crate::Config) -> Option<Value> {
    Some(match path {
        "motion.minimize" => Value::String(c.motion.minimize.clone()),
        "motion.close" => Value::String(c.motion.close.clone()),
        "motion.open" => Value::String(c.motion.open.clone()),
        "motion.morph" => Value::String(c.motion.morph.clone()),
        "motion.snap" => Value::Integer(c.motion.snap.into()),
        "island.dock" => Value::Boolean(c.island.dock),
        "island.switcher" => Value::Boolean(c.island.switcher),
        "island.enabled" => Value::Boolean(c.island.enabled),
        "start.win_a" => Value::Boolean(c.start.win_a),
        "start.win_n" => Value::Boolean(c.start.win_n),
        "start.win_key" => Value::Boolean(c.start.win_key),
        "start.button" => Value::String(c.start.button.clone()),
        "glass.on" => Value::Boolean(c.glass.on),
        _ => return None,
    })
}

/// Whether one setting is on as its switch counts it: a text or number on
/// when it isn't the off value (Start's button counts only "windows" as off).
fn flip_on(flip: Flip, v: &Value) -> bool {
    match flip {
        Flip::Bool => v.as_bool() == Some(true),
        Flip::Text { off, .. } => v.as_str().is_some_and(|s| s != off),
        Flip::Number { off, .. } => v.as_integer().is_some_and(|n| n != off),
    }
}

impl Builtin {
    pub fn find(id: &str) -> Option<&'static Builtin> {
        BUILTINS.iter().find(|b| b.id == id)
    }

    /// On when any of its settings is.
    pub fn is_on(&self, config: &crate::Config) -> bool {
        self.keys.iter().any(|(path, flip)| builtin_value(path, config).is_some_and(|v| flip_on(*flip, &v)))
    }

    /// What to write to turn it on or off: each setting's path and value.
    /// Turning on leaves a setting that's already on as it is (Scale stays
    /// Scale); one that's off gets its default.
    pub fn flip(&self, config: &crate::Config, on: bool) -> Vec<(Vec<&'static str>, Value)> {
        self.keys
            .iter()
            .filter_map(|(path, flip)| {
                let now = builtin_value(path, config);
                let to = match (*flip, on) {
                    (Flip::Bool, on) => Value::Boolean(on),
                    (_, true) if now.as_ref().is_some_and(|v| flip_on(*flip, v)) => return None,
                    (Flip::Text { on, .. }, true) => Value::String(on.into()),
                    (Flip::Text { off, .. }, false) => Value::String(off.into()),
                    (Flip::Number { on, .. }, true) => Value::Integer(on),
                    (Flip::Number { off, .. }, false) => Value::Integer(off),
                };
                (now.as_ref() != Some(&to)).then(|| (path.split('.').collect(), to))
            })
            .collect()
    }
}

/// The hotkey fields of a manifest that send the mod a `hotkey` event, with
/// the combination each holds now (empty ones left out).
pub fn trigger_keys(m: &Manifest, values: &Table) -> Vec<(String, String)> {
    m.settings
        .iter()
        .filter(|f| matches!(f.kind, Kind::Hotkey { trigger: true }))
        .filter_map(|f| values.get(&f.key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(|s| (f.key.clone(), s.to_string())))
        .collect()
}

/// The `app_list` values of a mod's settings, together: every app a mod may ask
/// Glass about .
pub fn listed_apps(m: &Manifest, values: &Table) -> Vec<String> {
    m.settings
        .iter()
        .filter(|f| matches!(f.kind, Kind::AppList { .. }))
        .filter_map(|f| values.get(&f.key).and_then(Value::as_array))
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHIME: &str = include_str!("../../../examples/mods/focus-chime/mod.toml");
    const TINT: &str = include_str!("../../../examples/mods/app-tint/mod.toml");

    fn minimal(extra: &str) -> String {
        format!("id = \"tester\"\nname = \"Tester\"\nversion = \"1.0.0\"\nauthor = \"Me\"\nnightsky = \">=1.0.0\"\napi = 1\n{extra}")
    }

    fn problems(text: &str) -> Vec<String> {
        Manifest::parse(text, "tester").unwrap_err()
    }

    #[test]
    fn the_examples_parse() {
        let chime = Manifest::parse(CHIME, "focus-chime").unwrap();
        assert_eq!(chime.permissions, ["windows.read", "island"]);
        assert_eq!(chime.settings.len(), 6);
        assert_eq!(chime.memory_mb, 4);
        let tint = Manifest::parse(TINT, "app-tint").unwrap();
        assert_eq!(tint.field("colour").unwrap().default, Some(Value::String("#2323233A".into())));
        assert_eq!(tint.field("toggle").unwrap().kind, Kind::Hotkey { trigger: true });
        // Both ask for 1.2, the first Project Night Sky with mods: refused by 1.1, with words the user can read.
        for m in [&tint, &chime] {
            assert_eq!(m.compatible(Version(1, 1, 0)).unwrap_err(), "made for Project Night Sky >=1.2.0 (this is 1.1.0)");
            assert!(m.compatible(Version(1, 2, 0)).is_ok() && m.compatible(Version(1, 5, 0)).is_ok());
        }
    }

    #[test]
    fn every_problem_is_named_at_once() {
        let p = problems("id = \"Bad_Id\"\nname = \"\"\nversion = \"1.0\"\nnightsky = \"soon\"\napi = 0\npermissions = [\"disk\"]\npermisions = []\n");
        let joined = p.join("\n");
        for says in ["id: is 3 to 40", "name: is 1 to 40", "version: \"1.0\" is not a version", "author: is missing", "nightsky: in \"soon\"", "api: is 1 or more", "no permission \"disk\"", "permisions: not a key here"] {
            assert!(joined.contains(says), "missing {says:?} in\n{joined}");
        }
    }

    #[test]
    fn the_folder_must_be_the_id_and_nightsky_ids_are_kept() {
        assert!(problems(&minimal("").replace("tester\"", "other\""))[0].contains("folder is \"tester\""));
        assert!(!valid_id("nightsky-motion"));
        assert!(!valid_id("ab"));
        assert!(!valid_id("a-"));
        assert!(valid_id("app-tint"));
    }

    #[test]
    fn fields_are_checked() {
        for (field, says) in [
            ("key = \"x\"\ntype = \"slider\"\nlabel = \"X\"", "no type \"slider\""),
            ("key = \"x\"\ntype = \"number\"\nlabel = \"X\"\nmin = 5", "needs both min and max"),
            ("key = \"x\"\ntype = \"number\"\nlabel = \"X\"\nmin = 0\nmax = 10\ndefault = 20", "outside 0 to 10"),
            ("key = \"x\"\ntype = \"choice\"\nlabel = \"X\"\noptions = [{ value = \"a\", label = \"A\" }]", "has 2 to 32"),
            ("key = \"x\"\ntype = \"choice\"\nlabel = \"X\"\noptions = [{ value = \"a\", label = \"A\" }, { value = \"b\", label = \"B\" }]\ndefault = \"c\"", "\"c\" isn't one of a, b"),
            ("key = \"x\"\ntype = \"colour\"\nlabel = \"X\"\ndefault = \"#11223344\"", "doesn't take"),
            ("key = \"x\"\ntype = \"hotkey\"\nlabel = \"X\"\ndefault = \"t\"", "needs Ctrl, Alt"),
            ("key = \"x\"\ntype = \"app_list\"\nlabel = \"X\"\ndefault = [\"C:\\\\a.exe\"]", "isn't a program's file name"),
            ("key = \"x\"\ntype = \"bool\"\nlabel = \"X\"\nmax = 3", "max: not a key here"),
            ("key = \"X\"\ntype = \"bool\"\nlabel = \"X\"", "key: is 1 to 40"),
        ] {
            let p = problems(&minimal(&format!("[[settings]]\n{field}\n"))).join("\n");
            assert!(p.contains(says), "{field}: {p}");
        }
        let twice = minimal("[[settings]]\nkey = \"a\"\ntype = \"bool\"\nlabel = \"A\"\n[[settings]]\nkey = \"a\"\ntype = \"bool\"\nlabel = \"B\"\n");
        assert!(problems(&twice)[0].contains("used twice"));
    }

    #[test]
    fn show_if_looks_back_at_a_fitting_field() {
        let later = minimal("[[settings]]\nkey = \"a\"\ntype = \"bool\"\nlabel = \"A\"\nshow_if = { key = \"b\", equals = true }\n[[settings]]\nkey = \"b\"\ntype = \"bool\"\nlabel = \"B\"\n");
        assert!(problems(&later)[0].contains("isn't a field above"));
        let text = minimal("[[settings]]\nkey = \"a\"\ntype = \"text\"\nlabel = \"A\"\n[[settings]]\nkey = \"b\"\ntype = \"bool\"\nlabel = \"B\"\nshow_if = { key = \"a\", equals = \"x\" }\n");
        assert!(problems(&text)[0].contains("looks only at bool, choice and number"));
        let two = minimal("[[settings]]\nkey = \"a\"\ntype = \"bool\"\nlabel = \"A\"\n[[settings]]\nkey = \"b\"\ntype = \"bool\"\nlabel = \"B\"\nshow_if = { key = \"a\", equals = true, not = false }\n");
        assert!(problems(&two)[0].contains("exactly one"));
        let wrong = minimal("[[settings]]\nkey = \"a\"\ntype = \"bool\"\nlabel = \"A\"\n[[settings]]\nkey = \"b\"\ntype = \"bool\"\nlabel = \"B\"\nshow_if = { key = \"a\", equals = \"yes\" }\n");
        assert!(problems(&wrong)[0].contains("can't be a value"));
    }

    #[test]
    fn show_if_follows_the_values_and_hides_a_chain() {
        let m = Manifest::parse(
            &minimal(
                "[[settings]]\nkey = \"on\"\ntype = \"bool\"\nlabel = \"On\"\ndefault = true\n\
                 [[settings]]\nkey = \"style\"\ntype = \"choice\"\nlabel = \"Style\"\noptions = [{ value = \"a\", label = \"A\" }, { value = \"b\", label = \"B\" }, { value = \"c\", label = \"C\" }]\nshow_if = { key = \"on\", equals = true }\n\
                 [[settings]]\nkey = \"size\"\ntype = \"number\"\nlabel = \"Size\"\nmin = 0\nmax = 10\nshow_if = { key = \"style\", in = [\"b\", \"c\"] }\n\
                 [[settings]]\nkey = \"words\"\ntype = \"text\"\nlabel = \"Words\"\nshow_if = { key = \"size\", not = 0 }\n",
            ),
            "tester",
        )
        .unwrap();
        let at = |stored: &str| m.values(Some(&stored.parse::<Table>().unwrap())).values;
        let v = at("");
        assert!(m.visible("style", &v));
        assert!(!m.visible("size", &v), "style is a");
        let v = at("style = \"c\"\nsize = 3.0");
        assert!(m.visible("size", &v) && m.visible("words", &v), "3.0 is not 0");
        let v = at("style = \"c\"\nsize = 0");
        assert!(!m.visible("words", &v));
        // Off hides style, so size and words go too, whatever they say.
        let v = at("on = false\nstyle = \"c\"\nsize = 3");
        assert!(!m.visible("style", &v) && !m.visible("size", &v) && !m.visible("words", &v));
    }

    #[test]
    fn stored_values_fall_back_or_fit_and_are_noted() {
        let chime = Manifest::parse(CHIME, "focus-chime").unwrap();
        let stored: Table = "apps = [\"code.exe\", \"CODE.EXE\"]\nstyle = \"loud\"\nquiet_ms = 9000\nmessage = 5\nmade_up = 1\n".parse().unwrap();
        let v = chime.values(Some(&stored));
        assert_eq!(v.values["apps"], Value::Array(vec![Value::String("code.exe".into())]));
        assert_eq!(v.values["style"], Value::String("chip".into()));
        assert_eq!(v.values["quiet_ms"], Value::Integer(5000));
        assert_eq!(v.values["message"], Value::String("Now in {app}".into()));
        assert_eq!(v.values["with_title"], Value::Boolean(false));
        assert!(!v.values.contains_key("look"), "a heading has no value");
        let notes = v.notes.join("\n");
        for says in ["apps: an app listed twice", "style: \"loud\" isn't one of", "quiet_ms: 9000 is outside", "message: is text", "made_up: not a setting"] {
            assert!(notes.contains(says), "missing {says:?} in\n{notes}");
        }
        assert!(chime.values(None).notes.is_empty());
    }

    #[test]
    fn a_value_to_save_is_checked_and_tidied() {
        let tint = Manifest::parse(TINT, "app-tint").unwrap();
        assert_eq!(tint.check_value("colour", &Value::String("#a0b0c0ff".into())).unwrap().0, Value::String("#A0B0C0FF".into()));
        assert_eq!(tint.check_value("toggle", &Value::String(" Ctrl+Alt+T ".into())).unwrap().0, Value::String("ctrl+alt+t".into()));
        assert_eq!(tint.check_value("toggle", &Value::String("".into())).unwrap().0, Value::String("".into()));
        assert!(tint.check_value("toggle", &Value::String("ctrl+alt".into())).is_err(), "modifiers alone aren't a key");
        assert!(tint.check_value("toggle", &Value::String("f13".into())).is_ok());
        assert_eq!(tint.check_value("frame_px", &Value::Float(4.6)).unwrap().0, Value::Integer(5));
        assert!(tint.check_value("frame_px", &Value::Integer(40)).unwrap().1.is_some());
        assert!(tint.check_value("nope", &Value::Boolean(true)).unwrap_err().contains("no setting"));
        let file = Kind::File { folder: false, extensions: vec!["png".into()] };
        assert!(check(&file, &Value::String("C:\\a\\b.PNG".into())).is_ok());
        assert!(check(&file, &Value::String("b.png".into())).is_err());
        assert!(check(&file, &Value::String("C:\\b.jpg".into())).is_err());
    }

    #[test]
    fn ranges_hold_every_comparator() {
        let r = Range::parse(">=1.5.0, <2.0.0").unwrap();
        assert!(r.allows(Version(1, 5, 0)) && r.allows(Version(1, 9, 3)));
        assert!(!r.allows(Version(1, 4, 9)) && !r.allows(Version(2, 0, 0)));
        assert!(Range::parse("1.2.0").unwrap().allows(Version(3, 0, 0)));
        assert!(Range::parse("=1.2.0").unwrap().allows(Version(1, 2, 0)));
        assert!(!Range::parse(">1.2.0").unwrap().allows(Version(1, 2, 0)));
        assert!(Range::parse("<=1.2.0").unwrap().allows(Version(1, 2, 0)));
        assert!(Range::parse("^1.2").is_err());
        assert!(Version::parse("1.2.x").is_err() && Version::parse("1.2.3.4").is_err() && Version::parse("1..3").is_err());
    }

    #[test]
    fn a_newer_api_is_refused() {
        let m = Manifest::parse(&minimal("").replace("api = 1", "api = 2"), "tester").unwrap();
        assert!(m.compatible(Version(9, 0, 0)).unwrap_err().contains("newer Project Night Sky"));
    }

    #[test]
    fn a_path_inside_a_mod_stays_inside() {
        assert_eq!(inner_path("lib\\util.luau").unwrap(), "lib/util.luau");
        assert_eq!(inner_path("README.md").unwrap(), "README.md");
        for (path, says) in [
            ("../evil.luau", "inside"),
            ("lib/../../x.luau", "inside"),
            ("/abs.luau", "inside"),
            ("C:/x.luau", "inside"),
            ("main.luau:stream", "inside"),
            ("a//b.luau", "inside"),
            ("./main.luau", "inside"),
            (".hidden.luau", "hidden"),
            ("con.luau", "device"),
            ("lib/COM1.txt", "device"),
            ("run.exe", "files a mod may have"),
            ("tool.dll", "files a mod may have"),
            ("a/b/c/d/e.luau", "four folders"),
            ("sp ace.luau", "letters"),
            ("ünï.luau", "letters"),
            ("x.luau.", "unfinished"),
        ] {
            let e = inner_path(path).unwrap_err();
            assert!(e.contains(says), "{path}: {e}");
        }
    }

    #[test]
    fn an_import_is_checked_before_anything_is_copied() {
        let f = |list: &[(&str, u64)]| list.iter().map(|(p, s)| (p.to_string(), *s)).collect::<Vec<_>>();
        let ok = check_files(&f(&[("mod.toml", 100), ("main.luau", 100), ("lib/a.luau", 10), ("icon.png", 10)]), true).unwrap();
        assert_eq!(ok.len(), 4);
        // A zip may hold nothing else; a folder's other files are left behind.
        assert!(check_files(&f(&[("mod.toml", 1), ("main.luau", 1), ("payload.exe", 1)]), true).unwrap_err()[0].contains("payload.exe"));
        assert_eq!(check_files(&f(&[("mod.toml", 1), ("main.luau", 1), ("payload.exe", 1)]), false).unwrap().len(), 2);
        // A path out of the folder is refused even from a folder.
        assert!(check_files(&f(&[("mod.toml", 1), ("main.luau", 1), ("../x.luau", 1)]), false).is_err());
        let big = check_files(&f(&[("mod.toml", 1), ("main.luau", MOST_FILE_BYTES + 1)]), true).unwrap_err();
        assert!(big.iter().any(|p| p.contains("over 1 MB")), "{big:?}");
        let total = check_files(&f(&[("mod.toml", 1), ("main.luau", 1), ("a.luau", MOST_FILE_BYTES), ("b.luau", MOST_FILE_BYTES), ("c.luau", MOST_FILE_BYTES), ("d.luau", MOST_FILE_BYTES)]), true).unwrap_err();
        assert!(total.iter().any(|p| p.contains("4 MB")), "{total:?}");
        let twice = check_files(&f(&[("mod.toml", 1), ("main.luau", 1), ("Main.luau", 1)]), true).unwrap_err();
        assert!(twice[0].contains("twice"));
        let missing = check_files(&f(&[("mod.toml", 1)]), true).unwrap_err();
        assert!(missing[0].contains("main.luau"));
        let many: Vec<(String, u64)> = (0..=MOST_FILES).map(|i| (format!("f{i}.txt"), 1)).chain([("mod.toml".into(), 1), ("main.luau".into(), 1)]).collect();
        assert!(check_files(&many, true).unwrap_err().iter().any(|p| p.contains("at most")));
    }

    #[test]
    fn each_action_needs_its_permission() {
        assert_eq!(action_needs("volume:master:+5", "me").unwrap(), "actions");
        assert_eq!(action_needs("media:play_pause", "me").unwrap(), "actions");
        assert_eq!(action_needs("desktop:next", "me").unwrap(), "actions");
        for strong in ["exec:x", "run:notepad.exe", "launch:spotify", "script:date", "activity:x\nStop", "system:shutdown"] {
            assert_eq!(action_needs(strong, "me").unwrap(), "programs", "{strong}");
        }
        assert_eq!(action_needs("keys:ctrl+c", "me").unwrap(), "input.send");
        assert_eq!(action_needs(" text:hello", "me").unwrap(), "input.send");
        assert_eq!(action_needs("mod:me:go", "me").unwrap(), "actions");
        assert!(action_needs("mod:other:go", "me").is_err());
    }

    #[test]
    fn built_ins_turn_their_own_settings() {
        let c = crate::Config::defaults();
        let motion = Builtin::find("nightsky-window-motion").unwrap();
        assert!(motion.is_on(&c));
        let off = motion.flip(&c, false);
        assert_eq!(off.len(), 4);
        assert_eq!(off[0], (vec!["motion", "minimize"], Value::String("off".into())));
        // On again: what's already on some other way stays.
        let c = crate::Config::parse("[motion]\nminimize = \"scale\"\nclose = \"off\"\nopen = \"off\"\nmorph = \"off\"\n").unwrap();
        assert!(motion.is_on(&c));
        let on = motion.flip(&c, true);
        assert_eq!(on, vec![(vec!["motion", "close"], Value::String("dissolve".into())), (vec!["motion", "open"], Value::String("rise".into())), (vec!["motion", "morph"], Value::String("morph".into()))]);
        let snap = Builtin::find("nightsky-arrangement").unwrap();
        let c = crate::Config::parse("[motion]\nsnap = 0\n").unwrap();
        assert!(!snap.is_on(&c));
        assert_eq!(snap.flip(&c, true), vec![(vec!["motion", "snap"], Value::Integer(25))]);
        let start = Builtin::find("nightsky-start").unwrap();
        let c = crate::Config::parse("[start]\nbutton = \"windows\"\n").unwrap();
        assert!(!start.is_on(&c));
        assert_eq!(start.flip(&c, true), vec![(vec!["start", "button"], Value::String("nightsky".into()))]);
        // Every built-in reads a setting there is.
        let c = crate::Config::defaults();
        for b in BUILTINS {
            assert!(b.id.starts_with("nightsky-") && !b.keys.is_empty(), "{}", b.id);
            for (path, _) in b.keys {
                assert!(builtin_value(path, &c).is_some(), "{path}");
            }
            // Off and on again comes back to the same settings.
            let off = b.flip(&c, false);
            assert!(!off.is_empty() || !b.is_on(&c), "{}", b.id);
        }
        // Nothing to write when it's already as asked.
        let glass = Builtin::find("nightsky-glass").unwrap();
        assert!(glass.flip(&c, false).is_empty());
        assert_eq!(glass.flip(&c, true), vec![(vec!["glass", "on"], Value::Boolean(true))]);
    }

    #[test]
    fn trigger_keys_and_listed_apps_come_from_the_schema() {
        let tint = Manifest::parse(TINT, "app-tint").unwrap();
        let values = tint.values(None).values;
        assert_eq!(trigger_keys(&tint, &values), [("toggle".to_string(), "ctrl+alt+t".to_string())]);
        assert_eq!(listed_apps(&tint, &values), ["mspaint.exe"]);
        let mut cleared = values.clone();
        cleared.insert("toggle".into(), Value::String(String::new()));
        assert!(trigger_keys(&tint, &cleared).is_empty());
    }
}
