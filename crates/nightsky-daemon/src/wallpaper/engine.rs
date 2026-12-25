//! Wallpaper Engine, driven from outside through its own command line.
//!
//! What was proved on Wallpaper Engine 2.8.42, and what this follows:
//! - screens are named `-location MonitorN`, N from `config.json`'s monitor
//!   map; `-location 0` and device paths fail;
//! - `applyProperties` only works with the command line passed literally, and
//!   it isn't saved anywhere, so Project Night Sky keeps its own copy and applies it again
//!   after every wallpaper change and every start of Wallpaper Engine;
//! - a `-control` call while Wallpaper Engine isn't running *becomes* Wallpaper
//!   Engine and never returns, so nothing is sent unless it's running, and the
//!   calls are never waited on;
//! - `getWallpaper` writes to a console only: the state is read from
//!   `config.json`.
//!
//! Nothing here opens a `scene.pkg` or writes Wallpaper Engine's files.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Map, Value, json};

/// Wallpaper Engine's Steam app id.
pub const APP_ID: &str = "431960";

/// How long after Wallpaper Engine appears before our properties go back on
/// (it loads the wallpapers first).
pub const START_SETTLE: Duration = Duration::from_secs(4);

/// How long a wanted pause or play must hold before it's sent.
pub const PLAYBACK_SETTLE: Duration = Duration::from_millis(800);

#[derive(Clone, Debug)]
pub struct Install {
    pub dir: PathBuf,
    pub workshop: PathBuf,
}

impl Install {
    /// Wallpaper Engine's install, through Steam's own files.
    pub fn find() -> Option<Install> {
        let (_, dir) = nightsky_win::steam::game(APP_ID)?;
        let dir = PathBuf::from(dir);
        if !dir.join("wallpaper64.exe").is_file() && !dir.join("wallpaper32.exe").is_file() {
            return None;
        }
        // <library>\steamapps\common\wallpaper_engine → <library>\steamapps\workshop\content\431960
        let workshop = dir.parent().and_then(Path::parent).map(|apps| apps.join("workshop").join("content").join(APP_ID)).unwrap_or_default();
        Some(Install { dir, workshop })
    }

    pub fn exe(&self) -> PathBuf {
        let x64 = self.dir.join("wallpaper64.exe");
        if x64.is_file() { x64 } else { self.dir.join("wallpaper32.exe") }
    }

    pub fn config(&self) -> PathBuf {
        self.dir.join("config.json")
    }
}

/// Whether Wallpaper Engine is running now.
pub fn running() -> bool {
    nightsky_win::programs::any_running(&["wallpaper64.exe", "wallpaper32.exe"])
}

// ---------------------------------------------------------------- library

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rating {
    Everyone,
    Questionable,
    Mature,
}

impl Rating {
    /// Anything unknown counts as the strictest, so it's hidden by default.
    pub fn of(text: &str) -> Rating {
        match text.trim().to_ascii_lowercase().as_str() {
            "everyone" => Rating::Everyone,
            "questionable" => Rating::Questionable,
            _ => Rating::Mature,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Rating::Everyone => "everyone",
            Rating::Questionable => "questionable",
            Rating::Mature => "mature",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Slider { min: f64, max: f64, step: Option<f64>, fraction: bool },
    Color,
    Bool,
    Combo(Vec<(String, Value)>),
    Text,
    File,
    Directory,
    Group,
    GroupEnd,
    /// Layout only: a title, a line of text, a picture or a divider.
    Layout(String),
    Other(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prop {
    pub key: String,
    pub label: String,
    pub kind: Kind,
    pub value: Value,
    pub order: i64,
    pub condition: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// The folder's name (the workshop id for workshop items).
    pub id: String,
    pub title: String,
    /// scene, web, video, application, preset…
    pub kind: String,
    /// The `project.json` path: what `openWallpaper -file` takes.
    pub project: PathBuf,
    pub preview: Option<PathBuf>,
    pub rating: Rating,
    pub tags: Vec<String>,
    /// The colour Wallpaper Engine hands to Windows' accent ("0 0 0": none).
    pub scheme: Option<[u8; 3]>,
    pub props: Vec<Prop>,
    /// The content file (`file` in `project.json`): a video item's video.
    pub file: Option<PathBuf>,
}

/// `"r g b"`, each 0–1, as bytes.
pub fn parse_colour(text: &str) -> Option<[u8; 3]> {
    let parts: Vec<f64> = text.split_whitespace().filter_map(|p| p.parse().ok()).collect();
    if parts.len() < 3 {
        return None;
    }
    let b = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some([b(parts[0]), b(parts[1]), b(parts[2])])
}

/// Bytes as Wallpaper Engine's `"r g b"`.
pub fn colour_text(rgb: [u8; 3]) -> String {
    let f = |v: u8| {
        let s = format!("{:.5}", v as f64 / 255.0);
        let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
        if s.is_empty() { "0".into() } else { s }
    };
    format!("{} {} {}", f(rgb[0]), f(rgb[1]), f(rgb[2]))
}

/// Wallpaper Engine's own labels are translation keys; the common ones read
/// as words, the rest lose their markup.
fn label(key: &str, text: &str) -> String {
    let words = match text {
        "ui_browse_properties_scheme_color" => "Scheme colour",
        "ui_browse_properties_alignment" => "Alignment",
        "ui_browse_properties_audio_volume" => "Volume",
        "ui_browse_properties_audio_playback_rate" => "Playback rate",
        "ui_browse_properties_audio" => "Audio",
        "ui_browse_properties_audio_processing" => "Audio processing",
        "ui_browse_properties_background_color" => "Background colour",
        _ => "",
    };
    if !words.is_empty() {
        return words.into();
    }
    let mut out = String::new();
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.is_empty() { key.to_string() } else { out }
}

pub fn parse_props(general: &Value) -> Vec<Prop> {
    let Some(map) = general.get("properties").and_then(Value::as_object) else { return Vec::new() };
    let mut out: Vec<Prop> = map
        .iter()
        .filter_map(|(key, p)| {
            let p = p.as_object()?;
            let num = |k: &str| p.get(k).and_then(Value::as_f64);
            let kind = match p.get("type").and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase().as_str() {
                "slider" => Kind::Slider { min: num("min").unwrap_or(0.0), max: num("max").unwrap_or(100.0), step: num("step"), fraction: p.get("fraction").and_then(Value::as_bool).unwrap_or(false) },
                "color" => Kind::Color,
                "bool" => Kind::Bool,
                "combo" => Kind::Combo(
                    p.get("options")
                        .and_then(Value::as_array)
                        .map(|o| o.iter().filter_map(|o| Some((label("", o.get("label")?.as_str().unwrap_or_default()), o.get("value")?.clone()))).collect())
                        .unwrap_or_default(),
                ),
                "textinput" => Kind::Text,
                "file" => Kind::File,
                "directory" => Kind::Directory,
                "group" => Kind::Group,
                "groupend" => Kind::GroupEnd,
                t @ ("title" | "text" | "image" | "divider") => Kind::Layout(t.into()),
                t => Kind::Other(t.into()),
            };
            Some(Prop {
                key: key.clone(),
                label: label(key, p.get("text").and_then(Value::as_str).unwrap_or_default()),
                kind,
                value: p.get("value").cloned().unwrap_or(Value::Null),
                order: p.get("order").and_then(Value::as_i64).unwrap_or(0),
                condition: p.get("condition").and_then(Value::as_str).map(str::to_string).filter(|c| !c.trim().is_empty()),
            })
        })
        .collect();
    out.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.key.cmp(&b.key)));
    out
}

/// One project from its `project.json` text (`folder` is where it lives).
pub fn parse_project(text: &str, folder: &Path) -> Option<Item> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let general = v.get("general").cloned().unwrap_or(Value::Null);
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let preview = Some(s("preview")).filter(|p| !p.is_empty() && !p.contains("..")).map(|p| folder.join(p)).filter(|p| p.is_file());
    let scheme = general.pointer("/properties/schemecolor/value").and_then(Value::as_str).and_then(parse_colour).filter(|c| *c != [0, 0, 0]);
    Some(Item {
        id: folder.file_name()?.to_string_lossy().into_owned(),
        title: Some(s("title")).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
        kind: s("type").to_ascii_lowercase(),
        project: folder.join("project.json"),
        preview,
        rating: Rating::of(v.get("contentrating").and_then(Value::as_str).unwrap_or("Everyone")),
        tags: v.get("tags").and_then(Value::as_array).map(|t| t.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default(),
        scheme,
        props: parse_props(&general),
        file: Some(s("file")).filter(|f| !f.is_empty() && !f.contains("..")).map(|f| folder.join(f)),
    })
}

/// The library, re-reading only `project.json` files that changed.
#[derive(Default)]
pub struct Library {
    seen: HashMap<PathBuf, (SystemTime, Item)>,
}

impl Library {
    pub fn refresh(&mut self, install: &Install) -> Vec<Item> {
        let mut folders = Vec::new();
        for root in [install.workshop.clone(), install.dir.join("projects").join("myprojects")] {
            if let Ok(dir) = std::fs::read_dir(&root) {
                folders.extend(dir.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
            }
        }
        let mut items = Vec::new();
        let mut next = HashMap::new();
        for folder in folders {
            let project = folder.join("project.json");
            let Ok(modified) = std::fs::metadata(&project).and_then(|m| m.modified()) else { continue };
            let item = match self.seen.remove(&project) {
                Some((t, item)) if t == modified => Some(item),
                _ => std::fs::read_to_string(&project).ok().and_then(|text| parse_project(&text, &folder)),
            };
            if let Some(item) = item {
                items.push(item.clone());
                next.insert(project, (modified, item));
            }
        }
        self.seen = next;
        items.sort_by_key(|i| i.title.to_lowercase());
        items
    }
}

// ------------------------------------------------------------- conditions

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Value(Value),
    Key(String),
    Op(&'static str),
    Open,
    Close,
}

fn tokens(text: &str) -> Option<Vec<Token>> {
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '(' || ch == ')' {
            out.push(if ch == '(' { Token::Open } else { Token::Close });
            i += 1;
            continue;
        }
        if ch == '"' || ch == '\'' {
            let end = c[i + 1..].iter().position(|x| *x == ch)? + i + 1;
            out.push(Token::Value(Value::String(c[i + 1..end].iter().collect())));
            i = end + 1;
            continue;
        }
        let rest: String = c[i..c.len().min(i + 3)].iter().collect();
        if let Some(op) = ["===", "!==", "==", "!=", "<=", ">=", "&&", "||", "<", ">", "!"].into_iter().find(|op| rest.starts_with(op)) {
            out.push(Token::Op(match op {
                "===" => "==",
                "!==" => "!=",
                o => o,
            }));
            i += op.len();
            continue;
        }
        if ch.is_ascii_digit() || (ch == '-' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit() || *d == '.')) || ch == '.' {
            let start = i;
            i += 1;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.' || c[i] == 'e' || c[i] == 'E') {
                i += 1;
            }
            let n: f64 = c[start..i].iter().collect::<String>().parse().ok()?;
            out.push(Token::Value(json!(n)));
            continue;
        }
        if ch.is_alphanumeric() || ch == '_' {
            let start = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '.') {
                i += 1;
            }
            let word: String = c[start..i].iter().collect();
            out.push(match word.as_str() {
                "true" => Token::Value(Value::Bool(true)),
                "false" => Token::Value(Value::Bool(false)),
                "null" | "undefined" => Token::Value(Value::Null),
                _ => Token::Key(word.strip_suffix(".value").unwrap_or(&word).to_string()),
            });
            continue;
        }
        return None;
    }
    Some(out)
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn as_number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(*b as u8 as f64),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// JavaScript's loose equality, as far as these conditions need it.
fn loose_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::String(x), Value::String(y)) => x == y,
        _ => match (as_number(a), as_number(b)) {
            (Some(x), Some(y)) => (x - y).abs() < 1e-9,
            _ => a == b,
        },
    }
}

struct Eval<'a> {
    t: Vec<Token>,
    at: usize,
    values: &'a dyn Fn(&str) -> Value,
}

impl Eval<'_> {
    fn peek(&self) -> Option<&Token> {
        self.t.get(self.at)
    }
    fn eat(&mut self, op: &'static str) -> bool {
        if self.peek() == Some(&Token::Op(op)) {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn or(&mut self) -> Option<Value> {
        let mut v = self.and()?;
        while self.eat("||") {
            let r = self.and()?;
            v = Value::Bool(truthy(&v) || truthy(&r));
        }
        Some(v)
    }
    fn and(&mut self) -> Option<Value> {
        let mut v = self.compare()?;
        while self.eat("&&") {
            let r = self.compare()?;
            v = Value::Bool(truthy(&v) && truthy(&r));
        }
        Some(v)
    }
    fn compare(&mut self) -> Option<Value> {
        let a = self.unary()?;
        let op = match self.peek() {
            Some(Token::Op(op @ ("==" | "!=" | "<" | ">" | "<=" | ">="))) => *op,
            _ => return Some(a),
        };
        self.at += 1;
        let b = self.unary()?;
        Some(Value::Bool(match op {
            "==" => loose_eq(&a, &b),
            "!=" => !loose_eq(&a, &b),
            _ => {
                let (x, y) = (as_number(&a)?, as_number(&b)?);
                match op {
                    "<" => x < y,
                    ">" => x > y,
                    "<=" => x <= y,
                    _ => x >= y,
                }
            }
        }))
    }
    fn unary(&mut self) -> Option<Value> {
        let t = self.peek()?.clone();
        self.at += 1;
        match t {
            Token::Op("!") => Some(Value::Bool(!truthy(&self.unary()?))),
            Token::Value(v) => Some(v),
            Token::Key(k) => Some((self.values)(&k)),
            Token::Open => {
                let v = self.or()?;
                (self.peek() == Some(&Token::Close)).then(|| self.at += 1)?;
                Some(v)
            }
            _ => None,
        }
    }
}

/// Whether a property with this condition shows, given the values now.
/// Anything this can't read shows (a control too many beats one missing).
pub fn visible(condition: &str, values: &dyn Fn(&str) -> Value) -> bool {
    let Some(t) = tokens(condition) else { return true };
    let mut e = Eval { t, at: 0, values };
    match e.or() {
        Some(v) if e.at == e.t.len() => truthy(&v),
        _ => true,
    }
}

// ----------------------------------------------------------------- config

/// What `config.json` says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// `MonitorN` → the project file shown there.
    pub selected: BTreeMap<String, String>,
    /// Device path (as written there, `//?/DISPLAY#…`) → location N.
    pub monitors: Vec<(String, u32)>,
}

/// Reads the user's section: the one named like the Windows user, else the
/// only one that has a wallpaper config.
pub fn parse_config(text: &str, user: Option<&str>) -> Option<State> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let top = v.as_object()?;
    let has = |s: &&Value| s.pointer("/general/wallpaperconfig").is_some();
    let section = user.and_then(|u| top.iter().find(|(k, s)| k.eq_ignore_ascii_case(u) && has(s)).map(|(_, s)| s)).or_else(|| {
        let mut all = top.values().filter(has);
        let first = all.next();
        if all.next().is_some() { None } else { first }
    })?;
    let mut st = State::default();
    if let Some(sel) = section.pointer("/general/wallpaperconfig/selectedwallpapers").and_then(Value::as_object) {
        for (k, s) in sel {
            if let Some(f) = s.get("file").and_then(Value::as_str).filter(|f| !f.is_empty()) {
                st.selected.insert(k.clone(), f.to_string());
            }
        }
    }
    if let Some(map) = section.pointer("/general/user/monitormap").and_then(Value::as_object) {
        // Newest first, so a device seen twice takes its latest place.
        let mut list: Vec<(String, u32, i64)> = map.iter().filter_map(|(k, m)| Some((k.clone(), m.get("location")?.as_u64()? as u32, m.get("timestamp").and_then(Value::as_i64).unwrap_or(0)))).collect();
        list.sort_by_key(|m| std::cmp::Reverse(m.2));
        st.monitors = list.into_iter().map(|(k, l, _)| (k, l)).collect();
    }
    Some(st)
}

/// The same device path, whichever way the slashes lean.
pub fn same_device(a: &str, b: &str) -> bool {
    let n = |s: &str| s.replace('\\', "/").to_ascii_lowercase();
    n(a) == n(b)
}

/// The `MonitorN` for a screen (IDesktopWallpaper's monitor id). With one
/// screen and no match, the one location in use (or `Monitor0`, which is
/// where Wallpaper Engine puts a wallpaper given no screen).
pub fn location_for(state: &State, device: &str, screens: usize) -> Option<String> {
    if let Some((_, n)) = state.monitors.iter().find(|(d, _)| same_device(d, device)) {
        return Some(format!("Monitor{n}"));
    }
    if screens == 1 {
        return Some(if state.selected.len() == 1 { state.selected.keys().next().cloned().unwrap_or_default() } else { "Monitor0".into() });
    }
    None
}

/// An item's folder in one spelling, from any file in it: `config.json`
/// names the content (`scene.pkg`, `index.html`, a video), we name
/// `project.json`, and both mean the item.
pub fn item_key(file: &str) -> String {
    let p = file.replace('\\', "/").to_ascii_lowercase();
    match p.trim_end_matches('/').rsplit_once('/') {
        Some((folder, _)) => folder.to_string(),
        None => p,
    }
}

/// An id that can only name a folder (a Workshop number or a project's name).
pub fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' ' | '.')) && !id.contains("..")
}

/// One item, read from its own folder: the Workshop's, else your projects'.
pub fn read_item(install: &Install, id: &str) -> Option<Item> {
    if !id_ok(id) {
        return None;
    }
    [install.workshop.join(id), install.dir.join("projects").join("myprojects").join(id)].into_iter().find_map(|folder| item_in(&folder))
}

/// The item in `folder`, from its `project.json`.
pub fn item_in(folder: &Path) -> Option<Item> {
    std::fs::read_to_string(folder.join("project.json")).ok().and_then(|text| parse_project(&text, folder))
}

/// The item `config.json` names by one of its files.
pub fn item_at(file: &str) -> Option<Item> {
    let p = Path::new(file);
    let folder = if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("project.json")) || p.is_file() { p.parent()? } else { p };
    item_in(folder)
}

/// What every screen shows, for the wall: `[{screen, location, item, kind,
/// preview, file}]`, an item's details found by `find` from its file.
pub fn screens_json(state: Option<&State>, screens: &[String], find: &dyn Fn(&str) -> Option<Item>) -> Value {
    let n = screens.len();
    let list: Vec<Value> = screens
        .iter()
        .map(|screen| {
            let location = state.and_then(|st| location_for(st, screen, n));
            let file = location.as_ref().and_then(|l| state?.selected.get(l));
            let item = file.and_then(|f| find(f));
            json!({
                "screen": screen,
                "location": location,
                "item": item.as_ref().map(|i| i.id.clone()).or_else(|| file.map(|f| item_key(f).rsplit('/').next().unwrap_or_default().to_string())),
                "kind": item.as_ref().map(|i| i.kind.clone()),
                "preview": item.as_ref().and_then(|i| i.preview.as_ref()).map(|p| p.display().to_string()),
                "file": item.as_ref().and_then(|i| i.file.as_ref()).map(|p| p.display().to_string()),
            })
        })
        .collect();
    Value::Array(list)
}

/// An item as the wall takes it: `{id, kind, project, preview, file, scheme}`.
pub fn item_json(i: &Item) -> Value {
    json!({
        "id": i.id, "kind": i.kind, "project": i.project.display().to_string(),
        "preview": i.preview.as_ref().map(|p| p.display().to_string()),
        "file": i.file.as_ref().map(|p| p.display().to_string()),
        "scheme": i.scheme.map(|c| (u32::from(c[0]) << 16) | (u32::from(c[1]) << 8) | u32::from(c[2])),
    })
}

/// Wallpaper Engine now, read fresh: whether it's there and running, what
/// each screen shows, and `target`'s details. Reads files and the process
/// list; never calls Wallpaper Engine.
pub fn facts(install: Option<&Install>, target: Option<&str>) -> Value {
    let Some(install) = install else { return json!({ "installed": false, "running": false, "screens": [] }) };
    let user = nightsky_win::process::user().map(|u| u.rsplit('\\').next().unwrap_or_default().to_string());
    let state = std::fs::read_to_string(install.config()).ok().and_then(|text| parse_config(&text, user.as_deref()));
    let screens: Vec<String> = nightsky_win::wallpaper::monitors().into_iter().map(|m| m.id).collect();
    let target = target.and_then(|id| read_item(install, id)).map(|i| item_json(&i));
    json!({
        "installed": true,
        "running": running(),
        "config": install.config().display().to_string(),
        "screens": screens_json(state.as_ref(), &screens, &item_at),
        "target": target,
    })
}

// --------------------------------------------------------------- commands

#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    Open { project: PathBuf, location: String },
    Apply { location: String, props: Map<String, Value> },
    Close { location: String },
    /// An item in a borderless window of its own, past every screen's edge.
    Pose { project: PathBuf, size: (u32, u32) },
    /// That window goes.
    Unpose,
    Pause,
    Play,
}

#[derive(Debug, PartialEq)]
pub enum Refused {
    NotRunning,
    /// A path or value that can't be written on the command line safely.
    Unsafe,
    Start(String),
}

/// The window an item poses in, by name.
pub use nightsky_win::focus::POSING;
/// Where it is: Wallpaper Engine takes no negative place (it opens at 0), and
/// a window this far right is on no screen.
const POSE_X: i32 = 20_000;

fn location_ok(l: &str) -> bool {
    l.strip_prefix("Monitor").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// The arguments after the program name, exactly as Wallpaper Engine gets them.
pub fn arguments(c: &Control) -> Result<String, Refused> {
    match c {
        Control::Open { project, location } => {
            let p = project.to_string_lossy();
            if p.contains('"') || p.is_empty() || !location_ok(location) {
                return Err(Refused::Unsafe);
            }
            Ok(format!("-control openWallpaper -file \"{p}\" -location {location}"))
        }
        Control::Apply { location, props } => {
            let raw = serde_json::to_string(props).map_err(|_| Refused::Unsafe)?;
            // The block ends at the first `)~END`; a value can't carry one, nor a line break.
            if !location_ok(location) || props.is_empty() || raw.contains(")~END") || raw.contains(['\r', '\n', '\0']) {
                return Err(Refused::Unsafe);
            }
            Ok(format!("-control applyProperties -location {location} -properties RAW~({raw})~END"))
        }
        Control::Close { location } => location_ok(location).then(|| format!("-control closeWallpaper -location {location}")).ok_or(Refused::Unsafe),
        Control::Pose { project, size } => {
            let p = project.to_string_lossy();
            if p.contains('"') || p.is_empty() {
                return Err(Refused::Unsafe);
            }
            Ok(format!("-control openWallpaper -file \"{p}\" -playInWindow \"{POSING}\" -borderless -width {} -height {} -x {POSE_X} -y 0", size.0, size.1))
        }
        Control::Unpose => Ok(format!("-control closeWallpaper -location \"{POSING}\"")),
        Control::Pause => Ok("-control pause".into()),
        Control::Play => Ok("-control play".into()),
    }
}

/// Sends one call, only while Wallpaper Engine runs; never waits on it.
pub fn send(install: &Install, c: &Control) -> Result<(), Refused> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let args = arguments(c)?;
    if !running() {
        return Err(Refused::NotRunning);
    }
    std::process::Command::new(install.exe())
        .raw_arg(args)
        .current_dir(&install.dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
        .map_err(|e| Refused::Start(e.to_string()))
}

// ------------------------------------------------------- our own settings

/// Project Night Sky's copy of the properties set through it, per project and screen
/// location; Wallpaper Engine forgets them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Store {
    pub map: BTreeMap<String, BTreeMap<String, Map<String, Value>>>,
}

impl Store {
    pub fn parse(text: &str) -> Store {
        let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let mut s = Store::default();
        for (project, by) in v.as_object().into_iter().flatten() {
            for (loc, props) in by.as_object().into_iter().flatten() {
                if let Some(p) = props.as_object().filter(|p| !p.is_empty()) {
                    // Saved keys are folders already.
                    s.map.entry(project.replace('\\', "/").to_ascii_lowercase()).or_default().insert(loc.clone(), p.clone());
                }
            }
        }
        s
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(&self.map).unwrap_or_else(|_| "{}".into())
    }

    pub fn get(&self, project: &str, location: &str) -> Option<&Map<String, Value>> {
        self.map.get(&item_key(project))?.get(location).filter(|p| !p.is_empty())
    }

    /// Sets one value; `Null` forgets it (back to the wallpaper's own).
    pub fn set(&mut self, project: &str, location: &str, key: &str, value: Value) {
        let by = self.map.entry(item_key(project)).or_default();
        let props = by.entry(location.to_string()).or_default();
        if value.is_null() {
            props.remove(key);
        } else {
            props.insert(key.to_string(), value);
        }
        if props.is_empty() {
            by.remove(location);
        }
        if by.is_empty() {
            self.map.remove(&item_key(project));
        }
    }
}

// ------------------------------------------------------------- the tracker

/// Watches Wallpaper Engine start and its selection change, and says when
/// our properties must go on again.
#[derive(Debug, Default)]
pub struct Tracker {
    was_running: bool,
    started_at: Option<Instant>,
    selected: BTreeMap<String, String>,
    /// What we last asked for and since when (`true` = play).
    want: Option<(bool, Instant)>,
    sent: Option<bool>,
}

impl Tracker {
    /// One look. Returns the calls to make now.
    pub fn step(&mut self, now: Instant, is_running: bool, state: Option<&State>, store: &Store) -> Vec<Control> {
        let mut out = Vec::new();
        if is_running && !self.was_running {
            self.started_at = Some(now);
            // A fresh Wallpaper Engine plays, whatever we sent the last one.
            self.sent = None;
        }
        if !is_running {
            self.started_at = None;
        }
        self.was_running = is_running;
        let Some(state) = state else { return out };
        let settled = self.started_at.is_some_and(|t| now.duration_since(t) >= START_SETTLE);
        if settled {
            self.started_at = None;
            // Everything again, after a start.
            self.selected.clear();
        }
        if is_running && self.started_at.is_none() {
            for (loc, file) in &state.selected {
                if self.selected.get(loc).is_some_and(|f| item_key(f) == item_key(file)) {
                    continue;
                }
                if let Some(props) = store.get(file, loc) {
                    out.push(Control::Apply { location: loc.clone(), props: props.clone() });
                }
            }
            self.selected = state.selected.clone();
        }
        if let Some((play, since)) = self.want
            && is_running
            && self.started_at.is_none()
            && self.sent != Some(play)
            && now.duration_since(since) >= PLAYBACK_SETTLE
        {
            self.sent = Some(play);
            out.push(if play { Control::Play } else { Control::Pause });
        }
        out
    }

    /// Project Night Sky wants Wallpaper Engine playing (`Some(true)`), paused, or left
    /// to its own rules (`None`: if we paused it, it plays again).
    pub fn playback(&mut self, now: Instant, want: Option<bool>) {
        let want = match want {
            Some(w) => w,
            None if self.sent == Some(false) => true,
            None => {
                self.want = None;
                return;
            }
        };
        if self.want.map(|w| w.0) != Some(want) {
            self.want = Some((want, now));
        }
    }

    /// Forget what was applied where (after our own `openWallpaper`).
    pub fn forget(&mut self, location: &str) {
        self.selected.remove(location);
    }
}

// ------------------------------------------------------------- the runtime

/// How often Wallpaper Engine is looked at (process list and `config.json`'s
/// time) while it's a source.
pub const LOOK_EVERY: Duration = Duration::from_secs(2);
const LIBRARY_EVERY: Duration = Duration::from_secs(30);
/// Property changes are gathered this long before one call goes out.
const APPLY_GATHER: Duration = Duration::from_millis(150);

/// Wallpaper Engine as a source: on the wallpaper sources' thread.
pub struct Runtime {
    settings: nightsky_engine::wall_config::EngineSettings,
    install: Option<Install>,
    library: Library,
    items: Vec<Item>,
    library_at: Option<Instant>,
    store: Store,
    tracker: Tracker,
    config_time: Option<SystemTime>,
    state: Option<State>,
    running: bool,
    next_look: Option<Instant>,
    /// Locations whose properties changed and wait to be applied.
    dirty: Vec<String>,
}

fn store_path() -> PathBuf {
    super::root().join("we-props.json")
}

pub fn rating_limit(r: nightsky_engine::wall_config::Rating) -> Rating {
    use nightsky_engine::wall_config::Rating as R;
    match r {
        R::Everyone => Rating::Everyone,
        R::Questionable => Rating::Questionable,
        R::Mature => Rating::Mature,
    }
}

impl Runtime {
    pub fn new() -> Runtime {
        Runtime {
            settings: nightsky_engine::wall_config::EngineSettings { show: false, ..Default::default() },
            install: None,
            library: Library::default(),
            items: Vec::new(),
            library_at: None,
            store: Store::parse(&std::fs::read_to_string(store_path()).unwrap_or_default()),
            tracker: Tracker::default(),
            config_time: None,
            state: None,
            running: false,
            next_look: None,
            dirty: Vec::new(),
        }
    }

    pub fn set_settings(&mut self, s: nightsky_engine::wall_config::EngineSettings) {
        let was = self.settings.show;
        self.settings = s;
        if self.settings.show && !was {
            self.install = Install::find();
            self.library_at = None;
            self.next_look = Some(Instant::now());
        }
        if !self.settings.show {
            // Not ours to steer any more: if we paused it, it plays again.
            self.tracker.playback(Instant::now(), None);
            self.look(Instant::now());
            self.next_look = None;
        }
        if !self.settings.control_playback {
            self.tracker.playback(Instant::now(), None);
        }
    }

    pub fn next_wake(&self) -> Option<Instant> {
        self.next_look
    }

    /// One look: start and selection changes, gathered properties, playback.
    pub fn look(&mut self, now: Instant) {
        if self.settings.show {
            self.next_look = Some(now + LOOK_EVERY);
        }
        if self.install.is_none() && self.library_at.is_none_or(|t| now.duration_since(t) >= LIBRARY_EVERY) {
            self.install = Install::find();
        }
        let Some(install) = self.install.clone() else {
            self.library_at = Some(now);
            return;
        };
        if self.library_at.is_none_or(|t| now.duration_since(t) >= LIBRARY_EVERY) {
            self.items = self.library.refresh(&install);
            self.library_at = Some(now);
        }
        self.running = running();
        let t = std::fs::metadata(install.config()).and_then(|m| m.modified()).ok();
        if t != self.config_time || self.state.is_none() {
            self.config_time = t;
            // `DOMAIN\name`: Wallpaper Engine keys its settings by the name.
            let user = nightsky_win::process::user().map(|u| u.rsplit('\\').next().unwrap_or_default().to_string());
            self.state = std::fs::read_to_string(install.config()).ok().and_then(|text| parse_config(&text, user.as_deref()));
        }
        let mut calls = self.tracker.step(now, self.running, self.state.as_ref(), &self.store);
        for loc in std::mem::take(&mut self.dirty) {
            let Some(file) = self.state.as_ref().and_then(|s| s.selected.get(&loc)).cloned() else { continue };
            if let Some(props) = self.store.get(&file, &loc) {
                calls.retain(|c| !matches!(c, Control::Apply { location, .. } if *location == loc));
                calls.push(Control::Apply { location: loc, props: props.clone() });
            }
        }
        for c in calls {
            if let Err(e) = send(&install, &c) {
                crate::log::warn(format!("Wallpaper Engine call not made: {e:?}"));
            }
        }
    }

    fn screens_and_locations(&self) -> Vec<(String, Option<String>)> {
        let screens = nightsky_win::wallpaper::monitors();
        let n = screens.len();
        screens.into_iter().map(|s| (s.id.clone(), self.state.as_ref().and_then(|st| location_for(st, &s.id, n)))).collect()
    }

    fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    fn allowed(&self, i: &Item) -> bool {
        i.rating <= rating_limit(self.settings.rating)
    }

    /// Shows an item on one screen (or every screen with `None`).
    pub fn open(&mut self, id: &str, screen: Option<&str>) -> Result<(), String> {
        let install = self.install.clone().ok_or("Wallpaper Engine isn't installed")?;
        let item = self.item(id).filter(|i| self.allowed(i)).cloned().ok_or("not in the library")?;
        if !running() {
            return Err("Wallpaper Engine isn't running".into());
        }
        let targets: Vec<String> = self.screens_and_locations().into_iter().filter(|(s, _)| screen.is_none_or(|w| nightsky_win::wallpaper::same_screen(w, s))).filter_map(|(_, l)| l).collect();
        if targets.is_empty() {
            return Err("that screen isn't in Wallpaper Engine's list yet".into());
        }
        for location in targets {
            send(&install, &Control::Open { project: item.project.clone(), location: location.clone() }).map_err(|e| format!("{e:?}"))?;
            self.tracker.forget(&location);
        }
        self.next_look = Some(Instant::now() + Duration::from_millis(300));
        Ok(())
    }

    /// Sets (or with `Null`, forgets) one property for an item on a screen.
    pub fn set_prop(&mut self, id: &str, screen: &str, key: &str, value: Value) -> Result<(), String> {
        let item = self.item(id).cloned().ok_or("not in the library")?;
        if !item.props.iter().any(|p| p.key == key) {
            return Err("no such setting".into());
        }
        let location = self.screens_and_locations().into_iter().find(|(s, _)| nightsky_win::wallpaper::same_screen(s, screen)).and_then(|(_, l)| l).ok_or("that screen isn't in Wallpaper Engine's list yet")?;
        let project = item.project.to_string_lossy().into_owned();
        // Settings' colour pickers speak `#rrggbb`; Wallpaper Engine, `"r g b"`.
        let is_colour = item.props.iter().any(|p| p.key == key && p.kind == Kind::Color);
        let value = match value.as_str().and_then(|h| h.strip_prefix('#')).filter(|h| h.len() == 6 && is_colour) {
            Some(h) => match u32::from_str_radix(h, 16) {
                Ok(n) => json!(colour_text([(n >> 16) as u8, (n >> 8) as u8, n as u8])),
                Err(_) => return Err("not a colour".into()),
            },
            None => value,
        };
        // A forgotten value goes back to the wallpaper's own.
        let send_value = if value.is_null() { item.props.iter().find(|p| p.key == key).map(|p| p.value.clone()).unwrap_or(Value::Null) } else { value.clone() };
        self.store.set(&project, &location, key, value);
        let _ = std::fs::create_dir_all(super::root());
        let tmp = store_path().with_extension("json.part");
        if std::fs::write(&tmp, self.store.to_json()).and_then(|_| std::fs::rename(&tmp, store_path())).is_err() {
            crate::log::warn("Wallpaper Engine settings not saved");
        }
        let shown = self.state.as_ref().and_then(|s| s.selected.get(&location)).is_some_and(|f| item_key(f) == item_key(&project));
        if shown && self.running {
            if self.store.get(&project, &location).is_some() {
                self.dirty.push(location);
            } else if let Some(install) = &self.install {
                let mut one = Map::new();
                one.insert(key.to_string(), send_value);
                let _ = send(install, &Control::Apply { location, props: one });
            }
            self.next_look = Some(Instant::now() + APPLY_GATHER);
        }
        Ok(())
    }

    /// Takes Wallpaper Engine's wallpaper off a screen.
    pub fn close(&mut self, screen: &str) -> Result<(), String> {
        let install = self.install.clone().ok_or("Wallpaper Engine isn't installed")?;
        let location = self.screens_and_locations().into_iter().find(|(s, _)| nightsky_win::wallpaper::same_screen(s, screen)).and_then(|(_, l)| l).ok_or("that screen isn't in Wallpaper Engine's list yet")?;
        send(&install, &Control::Close { location: location.clone() }).map_err(|e| format!("{e:?}"))?;
        self.tracker.forget(&location);
        self.next_look = Some(Instant::now() + Duration::from_millis(300));
        Ok(())
    }

    /// Project Night Sky's wish for playback (`None`: Wallpaper Engine's own rules).
    pub fn playback(&mut self, want: Option<bool>) {
        let want = if self.settings.show && self.settings.control_playback { want } else { None };
        self.tracker.playback(Instant::now(), want);
        if self.next_look.is_none_or(|t| t > Instant::now() + PLAYBACK_SETTLE) {
            self.next_look = Some(Instant::now() + PLAYBACK_SETTLE);
        }
    }

    pub fn status_json(&self) -> Value {
        if !self.settings.show {
            return json!({ "shown": false });
        }
        if self.install.is_none() {
            return json!({ "shown": true, "installed": false });
        }
        let screens: Vec<Value> = self
            .screens_and_locations()
            .into_iter()
            .map(|(screen, loc)| {
                let file = loc.as_ref().and_then(|l| self.state.as_ref()?.selected.get(l)).cloned();
                let item = file.as_ref().and_then(|f| self.items.iter().find(|i| item_key(&i.project.to_string_lossy()) == item_key(f)));
                json!({ "screen": screen, "location": loc, "item": item.map(|i| i.id.clone()), "title": item.map(|i| i.title.clone()) })
            })
            .collect();
        let shown = self.items.iter().filter(|i| self.allowed(i)).count();
        json!({ "shown": true, "installed": true, "running": self.running, "items": shown, "hidden_by_rating": self.items.len() - shown, "screens": screens })
    }

    /// The library for Settings: what the rating allows, with each setting,
    /// its value on `screen` (ours, else the wallpaper's own) and whether it shows.
    pub fn library_json(&self, screen: Option<&str>) -> Value {
        let loc = screen.and_then(|w| self.screens_and_locations().into_iter().find(|(s, _)| nightsky_win::wallpaper::same_screen(s, w)).and_then(|(_, l)| l));
        let list: Vec<Value> = self
            .items
            .iter()
            .filter(|i| self.allowed(i))
            .map(|i| {
                let ours = loc.as_ref().and_then(|l| self.store.get(&i.project.to_string_lossy(), l));
                let value_of = |key: &str| ours.and_then(|o| o.get(key)).cloned().or_else(|| i.props.iter().find(|p| p.key == key).map(|p| p.value.clone())).unwrap_or(Value::Null);
                let props: Vec<Value> = i
                    .props
                    .iter()
                    .map(|p| {
                        let (kind, extra) = match &p.kind {
                            Kind::Slider { min, max, step, fraction } => ("slider", json!({ "min": min, "max": max, "step": step, "fraction": fraction })),
                            Kind::Color => ("color", Value::Null),
                            Kind::Bool => ("bool", Value::Null),
                            Kind::Combo(o) => ("combo", json!(o.iter().map(|(l, v)| json!({ "label": l, "value": v })).collect::<Vec<_>>())),
                            Kind::Text => ("text", Value::Null),
                            Kind::File => ("file", Value::Null),
                            Kind::Directory => ("directory", Value::Null),
                            Kind::Group => ("group", Value::Null),
                            Kind::GroupEnd => ("groupend", Value::Null),
                            Kind::Layout(t) => ("layout", json!(t)),
                            Kind::Other(t) => ("other", json!(t)),
                        };
                        let shows = p.condition.as_deref().is_none_or(|c| visible(c, &value_of));
                        json!({ "key": p.key, "label": p.label, "kind": kind, "extra": extra, "value": value_of(&p.key), "ours": ours.is_some_and(|o| o.contains_key(&p.key)), "shows": shows })
                    })
                    .collect();
                json!({
                    "id": i.id, "title": i.title, "kind": i.kind, "rating": i.rating.name(), "tags": i.tags,
                    "preview": i.preview.as_ref().map(|p| p.to_string_lossy().into_owned()),
                    "file": i.file.as_ref().map(|p| p.to_string_lossy().into_owned()),
                    "scheme": i.scheme.map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])),
                    "props": props,
                })
            })
            .collect();
        json!({ "location": loc, "items": list })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r#"{
        "?installdirectory": "x",
        "someone": {
            "general": {
                "user": { "monitormap": {
                    "//?/DISPLAY#AAA0001#5&1&UID1#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}": { "location": 1, "timestamp": 10 },
                    "//?/DISPLAY#BBB0002#5&2&UID2#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}": { "location": 0, "timestamp": 30 },
                    "//?/DISPLAY#AAA0001#5&1&UID1#{E6F07B5F-EE97-4A90-B076-33F57BF4EAA7}": { "location": 2, "timestamp": 50 },
                    "//./DISPLAY1": { "location": 0, "timestamp": 5 }
                } },
                "wallpaperconfig": { "selectedwallpapers": {
                    "Monitor0": { "file": "D:/lib/steamapps/workshop/content/431960/111/project.json" },
                    "Monitor2": { "file": "" }
                } }
            },
            "wproperties": {}
        }
    }"#;

    #[test]
    fn the_user_section_and_its_screens_are_read() {
        let st = parse_config(CONFIG, Some("Someone")).unwrap();
        assert_eq!(st.selected.len(), 1);
        assert!(st.selected["Monitor0"].ends_with("111/project.json"));
        // The newer entry for a device wins (location 2, not 1).
        let dev = r"\\?\DISPLAY#AAA0001#5&1&UID1#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        assert_eq!(location_for(&st, dev, 2).as_deref(), Some("Monitor2"));
        let other = r"\\?\DISPLAY#BBB0002#5&2&UID2#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        assert_eq!(location_for(&st, other, 2).as_deref(), Some("Monitor0"));
        // Unknown with two screens: refuse; with one: the location in use.
        assert_eq!(location_for(&st, r"\\?\DISPLAY#ZZZ", 2), None);
        assert_eq!(location_for(&st, r"\\?\DISPLAY#ZZZ", 1).as_deref(), Some("Monitor0"));
        // No user name match and one section: that section.
        assert!(parse_config(CONFIG, Some("nobody")).is_some());
        assert!(parse_config("not json", None).is_none());
    }

    #[test]
    fn commands_are_written_exactly() {
        let open = Control::Open { project: PathBuf::from(r"D:\lib\431960\111\project.json"), location: "Monitor0".into() };
        assert_eq!(arguments(&open).unwrap(), r#"-control openWallpaper -file "D:\lib\431960\111\project.json" -location Monitor0"#);
        let mut props = Map::new();
        props.insert("circle".into(), json!(false));
        props.insert("schemecolor".into(), json!("1 0.5 0"));
        let apply = Control::Apply { location: "Monitor1".into(), props };
        assert_eq!(arguments(&apply).unwrap(), r#"-control applyProperties -location Monitor1 -properties RAW~({"circle":false,"schemecolor":"1 0.5 0"})~END"#);
        assert_eq!(arguments(&Control::Pause).unwrap(), "-control pause");
        assert_eq!(arguments(&Control::Close { location: "Monitor3".into() }).unwrap(), "-control closeWallpaper -location Monitor3");
    }

    #[test]
    fn unsafe_commands_are_refused() {
        let bad_loc = Control::Open { project: PathBuf::from("a/project.json"), location: "0".into() };
        assert_eq!(arguments(&bad_loc), Err(Refused::Unsafe));
        let device = Control::Close { location: r"\\?\DISPLAY#X".into() };
        assert_eq!(arguments(&device), Err(Refused::Unsafe));
        let quote = Control::Open { project: PathBuf::from("a\" -x \"b"), location: "Monitor0".into() };
        assert_eq!(arguments(&quote), Err(Refused::Unsafe));
        let mut props = Map::new();
        props.insert("t".into(), json!("ends )~END here"));
        assert_eq!(arguments(&Control::Apply { location: "Monitor0".into(), props }), Err(Refused::Unsafe));
        assert_eq!(arguments(&Control::Apply { location: "Monitor0".into(), props: Map::new() }), Err(Refused::Unsafe));
    }

    #[test]
    fn the_wall_learns_what_each_screen_shows() {
        let st = parse_config(CONFIG, Some("someone")).unwrap();
        let screens = ["\\\\?\\DISPLAY#BBB0002#5&2&UID2#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}".to_string(), "\\\\?\\DISPLAY#AAA0001#5&1&UID1#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}".to_string()];
        let find = |f: &str| {
            (item_key(f).ends_with("/111")).then(|| Item {
                id: "111".into(),
                title: "Rain".into(),
                kind: "video".into(),
                project: PathBuf::from("D:/lib/111/project.json"),
                preview: Some(PathBuf::from("D:/lib/111/preview.jpg")),
                rating: Rating::Everyone,
                tags: Vec::new(),
                scheme: Some([255, 0, 0]),
                props: Vec::new(),
                file: Some(PathBuf::from("D:/lib/111/rain.mp4")),
            })
        };
        let v = screens_json(Some(&st), &screens, &find);
        assert_eq!(v[0]["location"], "Monitor0");
        assert_eq!((v[0]["item"].as_str(), v[0]["kind"].as_str(), v[0]["file"].as_str()), (Some("111"), Some("video"), Some("D:/lib/111/rain.mp4")));
        assert_eq!(v[1]["location"], "Monitor2");
        assert!(v[1]["item"].is_null(), "an empty file names nothing");
        assert_eq!(screens_json(None, &screens, &find)[0]["item"], Value::Null);
        let i = find("D:/lib/111/scene.pkg").unwrap();
        assert_eq!(item_json(&i)["scheme"], 0xFF0000);
        assert!(id_ok("2850239065") && id_ok("my project_1") && !id_ok("..\\x") && !id_ok("a/b") && !id_ok(""));
    }

    #[test]
    fn projects_and_their_properties_are_read() {
        let text = r#"{
            "title": "Calm <b>lake</b>", "type": "Web", "file": "index.html", "preview": "../escape.gif",
            "contentrating": "Questionable", "tags": ["Nature"],
            "general": { "properties": {
                "schemecolor": { "order": 0, "text": "ui_browse_properties_scheme_color", "type": "color", "value": "0.2 0.4 1" },
                "speed": { "order": 2, "text": "Speed", "type": "slider", "min": 1, "max": 10, "fraction": true, "value": 5 },
                "mode": { "order": 1, "text": "<span>Mode</span>", "type": "combo", "value": "b",
                          "options": [ { "label": "A", "value": "a" }, { "label": "B", "value": "b" } ] },
                "fast": { "order": 3, "text": "Fast", "type": "bool", "value": false, "condition": "mode.value == 'b'" }
            } }
        }"#;
        let it = parse_project(text, Path::new(r"D:\lib\431960\222")).unwrap();
        assert_eq!(it.id, "222");
        assert_eq!(it.title, "Calm <b>lake</b>");
        assert_eq!(it.kind, "web");
        assert_eq!(it.rating, Rating::Questionable);
        assert_eq!(it.preview, None, "a preview outside the folder is never followed");
        assert_eq!(it.scheme, Some([51, 102, 255]));
        let keys: Vec<&str> = it.props.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["schemecolor", "mode", "speed", "fast"]);
        assert_eq!(it.props[0].label, "Scheme colour");
        assert_eq!(it.props[1].label, "Mode");
        assert_eq!(it.props[1].kind, Kind::Combo(vec![("A".into(), json!("a")), ("B".into(), json!("b"))]));
        assert_eq!(it.props[2].kind, Kind::Slider { min: 1.0, max: 10.0, step: None, fraction: true });
        assert_eq!(it.props[3].condition.as_deref(), Some("mode.value == 'b'"));
        assert_eq!(Rating::of("weird"), Rating::Mature);
    }

    /// Read-only: finds the install, reads the library and `config.json`, and
    /// resolves every screen. Prints counts only; sends Wallpaper Engine nothing.
    #[test]
    #[ignore = "live: reads the real Wallpaper Engine's files"]
    fn live_read_only_look() {
        let Some(install) = Install::find() else {
            println!("Wallpaper Engine not installed");
            return;
        };
        // SAFETY: COM for this test thread (the wallpaper object).
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let items = Library::default().refresh(&install);
        let mut kinds = BTreeMap::new();
        let mut ratings = BTreeMap::new();
        for i in &items {
            *kinds.entry(i.kind.clone()).or_insert(0) += 1;
            *ratings.entry(i.rating.name()).or_insert(0) += 1;
        }
        let props: usize = items.iter().map(|i| i.props.len()).sum();
        let previews = items.iter().filter(|i| i.preview.is_some()).count();
        println!("items {} kinds {kinds:?} ratings {ratings:?} props {props} previews {previews} running {}", items.len(), running());
        let user = nightsky_win::process::user().map(|u| u.rsplit('\\').next().unwrap_or_default().to_string());
        let state = parse_config(&std::fs::read_to_string(install.config()).unwrap(), user.as_deref()).expect("config.json reads");
        let screens = nightsky_win::wallpaper::monitors();
        let selected_known = state.selected.values().filter(|f| items.iter().any(|i| item_key(&i.project.to_string_lossy()) == item_key(f))).count();
        println!("selected {} (in library {selected_known}) monitor map {} screens {}", state.selected.len(), state.monitors.len(), screens.len());
        for s in &screens {
            let exact = state.monitors.iter().any(|(d, _)| same_device(d, &s.id));
            println!("screen resolves to {:?} (exact match {exact})", location_for(&state, &s.id, screens.len()));
        }
        assert!(screens.iter().all(|s| location_for(&state, &s.id, screens.len()).is_some()));
    }

    #[test]
    fn conditions() {
        let vals = |k: &str| match k {
            "mode" => json!("b"),
            "count" => json!(3),
            "on" => json!(true),
            "off" => json!(false),
            "level" => json!("2"),
            _ => Value::Null,
        };
        let v = |c: &str| visible(c, &vals);
        assert!(v("mode.value == 'b'"));
        assert!(!v("mode.value != \"b\""));
        assert!(v("on.value"));
        assert!(!v("off.value"));
        assert!(v("!off.value && on.value"));
        assert!(v("off.value || count.value > 2"));
        assert!(!v("count.value >= 4"));
        assert!(v("level.value == 2"), "combo strings meet numbers loosely");
        assert!(v("level.value === 2"));
        assert!(v("(off.value || on.value) && mode.value == 'b'"));
        assert!(!v("missing.value"));
        // Unreadable conditions show the control.
        assert!(v("mode.value == "));
        assert!(v("foo(bar)"));
        assert!(v("a.value ? 1 : 2"));
    }

    #[test]
    fn colours_round_trip() {
        assert_eq!(parse_colour("1 0.5 0"), Some([255, 128, 0]));
        assert_eq!(parse_colour("1 0"), None);
        assert_eq!(colour_text([255, 0, 128]), "1 0 0.50196");
        assert_eq!(parse_colour(&colour_text([12, 200, 99])), Some([12, 200, 99]));
    }

    #[test]
    fn the_store_keeps_and_forgets_values() {
        let mut s = Store::default();
        s.set(r"D:\lib\111\project.json", "Monitor0", "speed", json!(3));
        assert_eq!(s.get("d:/LIB/111/project.json", "Monitor0").unwrap()["speed"], json!(3));
        let again = Store::parse(&s.to_json());
        assert_eq!(again, s);
        s.set("D:/lib/111/project.json", "Monitor0", "speed", Value::Null);
        assert!(s.map.is_empty());
        assert_eq!(Store::parse("garbage"), Store::default());
    }

    #[test]
    fn the_tracker_reapplies_after_a_start_and_a_change() {
        let t0 = Instant::now();
        let mut store = Store::default();
        store.set("D:/a/project.json", "Monitor0", "speed", json!(7));
        let mut st = State::default();
        st.selected.insert("Monitor0".into(), "D:/a/project.json".into());
        let mut tr = Tracker::default();
        // Not running: nothing.
        assert!(tr.step(t0, false, Some(&st), &store).is_empty());
        // Starts: nothing until it has settled.
        assert!(tr.step(t0 + Duration::from_secs(1), true, Some(&st), &store).is_empty());
        let after = tr.step(t0 + Duration::from_secs(1) + START_SETTLE, true, Some(&st), &store);
        assert_eq!(after.len(), 1);
        assert!(matches!(&after[0], Control::Apply { location, .. } if location == "Monitor0"));
        // Steady: nothing again.
        assert!(tr.step(t0 + Duration::from_secs(20), true, Some(&st), &store).is_empty());
        // The user picks another wallpaper we have nothing for: nothing; back to ours: applied.
        st.selected.insert("Monitor0".into(), "D:/b/project.json".into());
        assert!(tr.step(t0 + Duration::from_secs(21), true, Some(&st), &store).is_empty());
        st.selected.insert("Monitor0".into(), "D:/A/project.json".into());
        assert_eq!(tr.step(t0 + Duration::from_secs(22), true, Some(&st), &store).len(), 1);
        // The content file in the same folder is the same item.
        st.selected.insert("Monitor0".into(), "D:/a/scene.pkg".into());
        assert!(tr.step(t0 + Duration::from_secs(22) + Duration::from_millis(500), true, Some(&st), &store).is_empty(), "same item, nothing new");
        assert!(store.get("D:\\A\\scene.pkg", "Monitor0").is_some());
        // Our own open makes it apply again even with the same file.
        tr.forget("Monitor0");
        assert_eq!(tr.step(t0 + Duration::from_secs(23), true, Some(&st), &store).len(), 1);
    }

    #[test]
    fn playback_settles_and_is_sent_once_per_change() {
        let t0 = Instant::now();
        let store = Store::default();
        let st = State::default();
        let mut tr = Tracker::default();
        tr.step(t0, true, Some(&st), &store);
        let late = t0 + START_SETTLE * 2;
        tr.step(late, true, Some(&st), &store);
        tr.playback(late, Some(false));
        assert!(tr.step(late + Duration::from_millis(100), true, Some(&st), &store).is_empty(), "too soon");
        assert_eq!(tr.step(late + PLAYBACK_SETTLE, true, Some(&st), &store), vec![Control::Pause]);
        assert!(tr.step(late + PLAYBACK_SETTLE * 2, true, Some(&st), &store).is_empty(), "once");
        // A flicker back and forth inside the settle time sends nothing.
        let t1 = late + Duration::from_secs(10);
        tr.playback(t1, Some(true));
        tr.playback(t1 + Duration::from_millis(200), Some(false));
        assert!(tr.step(t1 + PLAYBACK_SETTLE * 2, true, Some(&st), &store).is_empty());
        // Handing back to Wallpaper Engine's own rules plays it again.
        tr.playback(t1 + Duration::from_secs(5), None);
        assert_eq!(tr.step(t1 + Duration::from_secs(7), true, Some(&st), &store), vec![Control::Play]);
        // Never sent while it isn't running; a new start forgets what we sent.
        tr.playback(t1 + Duration::from_secs(8), Some(false));
        assert!(tr.step(t1 + Duration::from_secs(10), false, Some(&st), &store).is_empty());
    }
}
