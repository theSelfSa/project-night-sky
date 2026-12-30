//! `nightsky.toml` as the settings app sees it: a JSON model of what every
//! control, wheel and app does (built-in mapping plus your changes), and edits
//! written with toml_edit so the file keeps its comments. Every edit is checked
//! by the same engine the background app runs before it is saved.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use nightsky_engine::{Action, Config, Context, Engine, Item as EngineItem, Target};
use serde_json::{Value, json};
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike};

pub const CONTROLS: [&str; 10] = [
    "top_left",
    "top_middle",
    "top_right",
    "side_left_upper",
    "side_left_lower",
    "side_right_upper",
    "side_right_lower",
    "knob_turn",
    "knob_press_turn",
    "knob_click",
];

/// Copies kept in `backups` before an import, a reset or a restore.
const BACKUPS_KEPT: usize = 20;

pub fn path() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Project Night Sky").join("nightsky.toml")
}

/// Your changes (an empty document when the file does not exist yet). A file
/// that exists but can't be read is an error, never an empty document: the next
/// edit would write that over your settings.
pub fn load() -> Result<DocumentMut, String> {
    read(&path())
}

/// The file as it is, letter for letter; nothing when there's none yet.
pub fn text() -> Result<String, String> {
    text_of(&path())
}

fn text_of(file: &Path) -> Result<String, String> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{} can't be read: {e}", file.display())),
    }
}

fn read(file: &Path) -> Result<DocumentMut, String> {
    text_of(file)?.parse::<DocumentMut>().map_err(|e| e.to_string())
}

/// When the file last changed, to notice edits made outside this app.
pub fn stamp() -> u64 {
    fs::metadata(path()).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
}

fn backups() -> PathBuf {
    path().with_file_name("backups")
}

/// Keeps the file as it is now, before something replaces it whole.
pub fn back_up(why: &str) -> Result<(), String> {
    let target = path();
    if !target.exists() {
        return Ok(());
    }
    let dir = backups();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    fs::copy(&target, dir.join(format!("nightsky-{at}-{why}.toml"))).map_err(|e| e.to_string())?;
    prune(&dir, BACKUPS_KEPT);
    Ok(())
}

/// Copies in this folder, newest first (their names sort by time).
fn newest_first(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.file_name().map(|n| n.to_os_string())));
    files
}

fn prune(dir: &Path, keep: usize) {
    for old in newest_first(dir).into_iter().skip(keep) {
        let _ = fs::remove_file(old);
    }
}

/// The last version the engine accepts, of the kept copies.
fn last_good(previous: &Path, backups: &Path) -> Option<String> {
    let copies = std::iter::once(previous.to_path_buf()).chain(newest_first(backups));
    copies.filter_map(|f| fs::read_to_string(f).ok()).find(|text| Config::parse(text).is_ok())
}

/// Settings as they came. Whether there's a dial isn't a matter of taste: it
/// stays as it was in `before`.
pub fn fresh(before: &str) -> DocumentMut {
    let mut doc = DocumentMut::new();
    if let Some(dial) = before.parse::<DocumentMut>().ok().and_then(|d| d.get("controls")?.get("dial")?.as_bool()) {
        doc["controls"] = toml_edit::table();
        doc["controls"]["dial"] = toml_edit::value(dial);
    }
    doc
}

/// Puts back the last good copy; what's there now is kept first.
pub fn restore() -> Result<DocumentMut, String> {
    let target = path();
    let text = last_good(&target.with_extension("toml.previous"), &backups()).ok_or("no good copy was found")?;
    let doc = text.parse::<DocumentMut>().map_err(|e| e.to_string())?;
    back_up("before-restore")?;
    save(&doc)?;
    Ok(doc)
}

/// The file's text, always starting with the explanation. toml_edit keeps
/// comments with the item they precede (or as trailing text in a file with
/// no settings), so the explanation is taken out wherever it ended up and put
/// back on top.
pub fn render(doc: &DocumentMut) -> String {
    let header = nightsky_engine::STARTER.trim_end();
    let text = doc.to_string().replace(header, "");
    let body = text.trim();
    if body.is_empty() { format!("{header}\n") } else { format!("{header}\n\n{body}\n") }
}

/// Checks with the engine, keeps the previous file, then replaces it. Gives
/// the text the file has now.
pub fn save(doc: &DocumentMut) -> Result<String, String> {
    let text = render(doc);
    save_text(&text)?;
    Ok(text)
}

/// The same for a text that's kept as it is.
pub fn save_text(text: &str) -> Result<(), String> {
    write_to(text, &path())
}

fn write_to(text: &str, target: &Path) -> Result<(), String> {
    Config::parse(text)?;
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let temp = target.with_extension("toml.saving");
    fs::write(&temp, text).map_err(|e| e.to_string())?;
    // A broken file stays out of the copy that a restore would go back to.
    if fs::read_to_string(target).is_ok_and(|now| Config::parse(&now).is_ok()) {
        let _ = fs::copy(target, target.with_extension("toml.previous"));
    }
    fs::rename(&temp, target).map_err(|e| e.to_string())
}

/// Project Night Sky's lock screen is on in these settings.
pub fn lock_on(doc: &DocumentMut) -> bool {
    Config::parse(&doc.to_string()).is_ok_and(|c| c.lock.on)
}

fn defaults() -> DocumentMut {
    nightsky_engine::DEFAULTS.parse().expect("the built-in mapping parses")
}

pub fn item_json(item: &Item) -> Value {
    match item {
        Item::Value(v) => value_json(v),
        Item::Table(t) => Value::Object(t.iter().map(|(k, v)| (k.to_string(), item_json(v))).collect()),
        Item::ArrayOfTables(a) => Value::Array(a.iter().map(|t| item_json(&Item::Table(t.clone()))).collect()),
        Item::None => Value::Null,
    }
}

fn value_json(v: &toml_edit::Value) -> Value {
    match v {
        toml_edit::Value::String(s) => json!(s.value()),
        toml_edit::Value::Integer(i) => json!(i.value()),
        toml_edit::Value::Float(f) => json!(f.value()),
        toml_edit::Value::Boolean(b) => json!(b.value()),
        toml_edit::Value::Array(a) => Value::Array(a.iter().map(value_json).collect()),
        toml_edit::Value::InlineTable(t) => Value::Object(t.iter().map(|(k, v)| (k.to_string(), value_json(v))).collect()),
        toml_edit::Value::Datetime(d) => json!(d.value().to_string()),
    }
}

/// JSON from the UI as a TOML value (strings, numbers, flags, lists, tables).
fn toml_of(v: &Value) -> Result<toml_edit::Value, String> {
    Ok(match v {
        Value::String(s) => s.as_str().into(),
        Value::Bool(b) => (*b).into(),
        Value::Number(n) if n.is_i64() => n.as_i64().unwrap_or_default().into(),
        Value::Number(n) => n.as_f64().unwrap_or_default().into(),
        Value::Array(items) => {
            let mut a = Array::new();
            for i in items {
                a.push(toml_of(i)?);
            }
            a.into()
        }
        Value::Object(fields) => {
            let mut t = InlineTable::new();
            for (k, v) in fields {
                if !v.is_null() {
                    t.insert(k.as_str(), toml_of(v)?);
                }
            }
            t.into()
        }
        Value::Null => return Err("empty value".into()),
    })
}

/// The table at a path, made where there's none yet. One written on a line of
/// its own, `map = { … }`, is changed where it stands and keeps all it has.
fn table<'a>(doc: &'a mut DocumentMut, path: &[&str]) -> Result<&'a mut dyn TableLike, String> {
    let mut at = doc.as_item_mut();
    for key in path {
        let on_a_line = at.is_value();
        let t = at.as_table_like_mut().ok_or_else(|| format!("{} isn't a table in your settings file", path.join(".")))?;
        if t.get(key).is_none_or(Item::is_none) {
            let new = if on_a_line {
                Item::Value(InlineTable::new().into())
            } else {
                let mut new = Table::new();
                new.set_implicit(true);
                Item::Table(new)
            };
            t.insert(key, new);
        }
        at = t.get_mut(key).ok_or("it was just put there")?;
    }
    at.as_table_like_mut().ok_or_else(|| format!("{} isn't a table in your settings file", path.join(".")))
}

/// Puts a value in a table. One that's there already changes in its place, and
/// what's written above and beside it stays.
fn put(t: &mut dyn TableLike, key: &str, value: toml_edit::Value) {
    match t.get_mut(key) {
        Some(Item::Value(old)) => {
            let decor = old.decor().clone();
            let mut new = in_the_style_of(old, value);
            *new.decor_mut() = decor;
            *old = new;
        }
        _ => {
            // On a line, the space before the `}` is the last one's: it moves along.
            let mut value = value;
            if let Some((_, Item::Value(last))) = t.iter_mut().last()
                && let Some(space) = last.decor().suffix().and_then(|s| s.as_str()).filter(|s| !s.is_empty() && s.trim_matches(' ').is_empty()).map(str::to_string)
            {
                last.decor_mut().set_suffix("");
                value.decor_mut().set_suffix(space);
            }
            t.insert(key, Item::Value(value));
        }
    }
}

/// A list written a line for each thing stays so, with what's written beside them.
fn in_the_style_of(old: &toml_edit::Value, new: toml_edit::Value) -> toml_edit::Value {
    let (Some(was), toml_edit::Value::Array(is)) = (old.as_array(), &new) else { return new };
    let before = |v: &toml_edit::Value| v.decor().prefix().and_then(|p| p.as_str()).unwrap_or_default().to_string();
    let Some(line) = was.iter().map(before).find(|p| p.contains('\n')) else { return new };
    // How the next one is set in: the last line of what's before the first.
    let line = format!("\n{}", line.rsplit('\n').next().unwrap_or_default());
    let mut left: Vec<&toml_edit::Value> = was.iter().collect();
    let mut out = Array::new();
    for v in is {
        match left.iter().position(|o| value_json(o) == value_json(v)) {
            Some(i) => out.push_formatted(left.remove(i).clone()),
            None => out.push_formatted(v.clone().decorated(line.as_str(), "")),
        }
    }
    out.set_trailing(was.trailing().clone());
    out.set_trailing_comma(was.trailing_comma());
    out.into()
}

/// Takes a setting out, and the tables that leaves empty.
fn take_out(doc: &mut DocumentMut, path: &[&str]) {
    let Some((key, parents)) = path.split_last() else { return };
    let mut at = Some(doc.as_item_mut());
    for parent in parents {
        at = at.and_then(|i| i.as_table_like_mut()).and_then(|t| t.get_mut(parent));
    }
    if at.and_then(|i| i.as_table_like_mut()).and_then(|t| t.remove(key)).is_some() {
        tidy(doc, parents);
    }
}

/// Removes the tables on this path that have nothing left in them. One you
/// wrote something above stays, and so does everything elsewhere.
pub fn tidy(doc: &mut DocumentMut, path: &[&str]) {
    fn prune(item: &mut Item, path: &[&str]) {
        let Some((key, rest)) = path.split_first() else { return };
        let Some(t) = item.as_table_like_mut() else { return };
        let Some(inner) = t.get_mut(key) else { return };
        prune(inner, rest);
        let written = |d: &toml_edit::Decor| [d.prefix(), d.suffix()].into_iter().flatten().any(|s| s.as_str().is_some_and(|s| s.replace(nightsky_engine::STARTER.trim_end(), "").contains('#')));
        let said = inner.as_table().is_some_and(|t| written(t.decor()));
        if !said && inner.as_table_like().is_some_and(|t| t.is_empty()) {
            t.remove(key);
        }
    }
    prune(doc.as_item_mut(), path);
}

fn context_of(key: &str) -> Result<Context, String> {
    Context::ALL.into_iter().find(|c| c.key() == key).ok_or_else(|| format!("unknown context {key}"))
}

fn target_kind(t: &Target) -> &'static str {
    match t {
        Target::Action(Action::None) => "none",
        Target::Action(_) => "action",
        Target::Turn(..) => "turn",
        Target::Intent(_) => "intent",
        Target::Wheel(_) | Target::List(_) => "wheel",
        Target::Switch(_) | Target::Type(_) => "action",
    }
}

/// Steam's games and whether each is hidden. Reads the disk, so only the Launch
/// page asks, and not on every save.
pub fn steam_games(doc: &DocumentMut) -> Vec<Value> {
    let hide = Config::parse(&doc.to_string()).map(|c| c.launch.hide).unwrap_or_default();
    let mut steam: Vec<Value> = nightsky_win::steam::installed()
        .into_iter()
        .map(|g| {
            let hidden = hide.iter().any(|h| g.name.to_lowercase().contains(&h.to_lowercase()));
            json!({ "name": g.name, "id": g.id, "hidden": hidden })
        })
        .collect();
    steam.sort_by_key(|g| g["name"].as_str().unwrap_or_default().to_lowercase());
    steam
}

/// The Launch page: your apps and games, the wallpaper folders.
fn launch_json(launch: &nightsky_engine::LaunchSettings) -> Value {
    let entries = |list: &[nightsky_engine::Launcher]| list.iter().map(|l| json!({ "name": l.name, "path": l.path, "art": l.art })).collect::<Vec<_>>();
    json!({
        "apps": entries(&launch.apps),
        "games": entries(&launch.games),
        "steam": launch.steam,
        "hide": launch.hide,
        "wallpapers": launch.wallpapers,
        "wallpaper_minutes": launch.wallpaper_minutes,
        "wallpaper_seconds": launch.wallpaper_seconds,
    })
}

fn wheel_item_json(item: &EngineItem, intents: &std::collections::HashMap<String, EngineItem>) -> Value {
    let (label, icon, enabled) = match &item.target {
        Target::Intent(name) => {
            let def = intents.get(name);
            let enabled = def.is_some_and(|d| !matches!(d.target, Target::Action(Action::None)));
            (
                item.label.clone().or_else(|| def.and_then(|d| d.label.clone())).unwrap_or_else(|| name.replace('_', " ")),
                item.icon.clone().or_else(|| def.and_then(|d| d.icon.clone())).unwrap_or_default(),
                enabled,
            )
        }
        _ => (item.name(), item.icon.clone().unwrap_or_default(), true),
    };
    json!({ "label": label, "icon": icon, "enabled": enabled, "kind": target_kind(&item.target) })
}

/// Everything the UI shows, as JSON.
pub fn model(doc: &DocumentMut) -> Value {
    let text = doc.to_string();
    let (config, error) = match Config::parse(&text) {
        Ok(c) => (c, None),
        Err(e) => (Config::defaults(), Some(e)),
    };
    let config_ignored = config.ignored.clone();
    let defaults = defaults();
    let engine = Engine::new(config.clone());
    let raw = |doc: &DocumentMut, path: &[&str]| -> Option<Value> {
        let mut item = doc.as_item();
        for key in path {
            item = item.get(key)?;
        }
        Some(item_json(item))
    };

    let contexts: Vec<Value> = Context::ALL
        .iter()
        .map(|&ctx| {
            let layout = config.layout(ctx).cloned().unwrap_or_default();
            let described = engine.describe(ctx);
            let controls: Vec<Value> = described
                .iter()
                .map(|(control, r)| {
                    let mine = raw(doc, &["contexts", ctx.key(), control]);
                    let built = raw(&defaults, &["contexts", ctx.key(), control]);
                    json!({
                        "control": control,
                        "label": r.label,
                        "icon": r.icon,
                        "kind": target_kind(&r.target),
                        "value": mine.clone().or(built.clone()),
                        "builtin": built,
                        "custom": mine.is_some(),
                    })
                })
                .collect();
            let intents: serde_json::Map<String, Value> = layout
                .intents
                .iter()
                .map(|(name, item)| {
                    let usual = raw(doc, &["contexts", ctx.key(), "intents", name]).or_else(|| raw(&defaults, &["contexts", ctx.key(), "intents", name]));
                    (name.clone(), json!({ "label": item.label.clone().unwrap_or_default(), "icon": item.icon.clone().unwrap_or_default(), "kind": target_kind(&item.target), "value": usual }))
                })
                .collect();
            json!({
                "key": ctx.key(),
                "name": layout.name,
                "controls": controls,
                "wheel": layout.wheel.iter().map(|i| wheel_item_json(i, &layout.intents)).collect::<Vec<_>>(),
                "wheel_value": raw(doc, &["contexts", ctx.key(), "wheel"]).or_else(|| raw(&defaults, &["contexts", ctx.key(), "wheel"])),
                "wheel_custom": raw(doc, &["contexts", ctx.key(), "wheel"]).is_some(),
                "intents": intents,
            })
        })
        .collect();

    let wheels: serde_json::Map<String, Value> = config
        .wheels
        .iter()
        .map(|(name, w)| {
            let empty = Default::default();
            (
                name.clone(),
                json!({
                    "title": w.title,
                    "items": w.items.iter().map(|i| wheel_item_json(i, &empty)).collect::<Vec<_>>(),
                    "value": raw(doc, &["wheels", name, "items"]).or_else(|| raw(&defaults, &["wheels", name, "items"])),
                    "custom": raw(doc, &["wheels", name, "items"]).is_some(),
                }),
            )
        })
        .collect();

    let builtin_apps: Vec<String> = defaults
        .get("app")
        .and_then(Item::as_array_of_tables)
        .map(|a| a.iter().filter_map(|t| t.get("name").and_then(|n| n.as_str()).map(str::to_string)).collect())
        .unwrap_or_default();
    let builtin_raw: Vec<Value> = defaults.get("app").and_then(Item::as_array_of_tables).map(|a| a.iter().map(|t| item_json(&Item::Table(t.clone()))).collect()).unwrap_or_default();
    let my_apps: Vec<Value> = apps_in(doc.get("app")).into_iter().map(|t| item_json(&Item::Table(t))).collect();
    let apps: Vec<Value> = config
        .apps
        .iter()
        .map(|app| {
            let mine = my_apps.iter().find(|a| a["name"] == app.name.as_str()).cloned();
            json!({
                "name": app.name,
                "context": app.context.map(|c| c.key()),
                "exe": app.matcher.exe.as_ref().map(|n| n.0.clone()).unwrap_or_default(),
                "title": app.matcher.title.as_ref().map(|n| n.0.clone()).unwrap_or_default(),
                "browser": app.matcher.browser,
                "playing_only": app.when == nightsky_engine::When::Playing,
                "space_pauses": app.space_pauses,
                "builtin": builtin_apps.contains(&app.name),
                "custom": mine.is_some(),
                "intents": app.intents.keys().cloned().collect::<Vec<_>>(),
                "mine": mine,
                "builtin_raw": builtin_raw.iter().find(|a| a["name"] == app.name.as_str()).cloned(),
            })
        })
        .collect();

    // Plain sections: built in, then yours on top.
    let section = |name: &str| -> Value {
        let mut out = raw(&defaults, &[name]).unwrap_or(json!({}));
        if let (Some(base), Some(Value::Object(mine))) = (out.as_object_mut(), raw(doc, &[name])) {
            for (k, v) in mine {
                base.insert(k, v);
            }
        }
        out
    };
    let mut integrations = section("integrations");
    if integrations["calendar"]["url"].is_null() {
        integrations["calendar"]["url"] = json!("");
    }
    // Its two older names are still read, and shown nowhere.
    let mut island = serde_json::to_value(&config.island).unwrap_or_default();
    if let Some(island) = island.as_object_mut() {
        island.remove("calm_wheel");
        island.remove("wheel_theme");
    }
    json!({
        "path": path().display().to_string(),
        "error": error,
        "ignored": config_ignored,
        "mine": mine(doc),
        "changes": crate::changes::history().list(),
        "contexts": contexts,
        "wheels": wheels,
        "apps": apps,
        "controls": controls_json(doc, &config, &defaults),
        "audio": serde_json::to_value(&config.audio).unwrap_or_default(),
        "settings": serde_json::to_value(&config.settings).unwrap_or_default(),
        "island": island,
        "motion": motion_json(&config),
        "appearance": crate::look::model(&config),
        "sounds": serde_json::to_value(&config.sounds).unwrap_or_default(),
        "exports": serde_json::to_value(config.exports).unwrap_or_default(),
        "integrations": integrations,
        "launch": launch_json(&config.launch),
        "start": serde_json::to_value(&config.start).unwrap_or_default(),
        "quick_look": serde_json::to_value(config.quick_look).unwrap_or_default(),
        "dock": serde_json::to_value(&config.dock).unwrap_or_default(),
        "panels": serde_json::to_value(&config.panels).unwrap_or_default(),
        "switcher": serde_json::to_value(&config.switcher).unwrap_or_default(),
        "glass": glass_json(&config),
        "wallpaper": serde_json::to_value(&config.wallpaper).unwrap_or_default(),
        "wallpaper_sets": serde_json::to_value(&config.wallpaper_sets).unwrap_or_default(),
        "wallpaper_video": serde_json::to_value(&config.wallpaper_video).unwrap_or_default(),
        "lock": serde_json::to_value(&config.lock).unwrap_or_default(),
        "wallpaper_sources": serde_json::to_value(&config.wallpaper_sources).unwrap_or_default(),
        "wallpaper_engine": serde_json::to_value(&config.wallpaper_engine).unwrap_or_default(),
        "live": serde_json::to_value(&config.live).unwrap_or_default(),
        "desk": serde_json::to_value(&config.desk).unwrap_or_default(),
        "awake": serde_json::to_value(&config.awake).unwrap_or_default(),
        "clipboard": serde_json::to_value(&config.clipboard).unwrap_or_default(),
    })
}

/// `[glass]`, its default rule filled in with what the engine does when a
/// part of it isn't set.
fn glass_json(config: &Config) -> Value {
    let mut glass = serde_json::to_value(&config.glass).unwrap_or_default();
    let mut rule = serde_json::to_value(nightsky_engine::GlassRule::BUILT_IN).unwrap_or_default();
    if let (Some(rule), Some(mine)) = (rule.as_object_mut(), glass["default"].as_object()) {
        rule.extend(mine.clone());
    }
    glass["default"] = rule;
    glass
}

/// `[motion]` as the Motion page shows it: how much Project Night Sky moves, Windows'
/// animation effects switch, and how other apps' windows move, each read the
/// way the daemon reads it.
fn motion_json(config: &Config) -> Value {
    let m = &config.motion;
    let (ctrl, alt, shift) = m.snap_off_keys();
    let snap_keys: Vec<&str> = [(ctrl, "ctrl"), (alt, "alt"), (shift, "shift")].into_iter().filter(|(on, _)| *on).map(|(_, k)| k).collect();
    json!({
        "mode": config.motion().key(),
        "windows_animates": nightsky_win::effects::animates(),
        "minimize": m.minimize_effect().key(),
        "close": m.close_effect().key(),
        "minimize_ms": m.minimize_time(),
        "close_ms": m.close_time(),
        "morph": if m.morph_on() { "morph" } else { "off" },
        "morph_ms": m.morph_time(),
        "open": if m.open_on() { "rise" } else { "off" },
        "open_ms": m.open_time(),
        "switch": if m.switch_on() { "arrive" } else { "off" },
        "switch_ms": m.switch_time(),
        "dust": m.dust_px(),
        "glide": m.glide,
        "snap": m.snap_px(),
        "snap_keys": snap_keys,
        "snap_resize": m.snap_resize,
        "snap_outline": m.snap_outline,
        "win_drag": m.win_drag,
        "slide_snap": m.slide_snap,
        "slowdown": m.slowdown_rate(),
    })
}

/// Every setting the file holds, by its dotted name, but for the lists that
/// have pages of their own (apps, wheels, keys and mods).
fn mine(doc: &DocumentMut) -> Vec<String> {
    const ELSEWHERE: [&str; 5] = ["app", "contexts", "wheels", "mods", "controls.map"];
    fn walk(t: &dyn TableLike, at: &str, out: &mut Vec<String>) {
        for (key, item) in t.iter() {
            let path = if at.is_empty() { key.to_string() } else { format!("{at}.{key}") };
            if ELSEWHERE.contains(&path.as_str()) {
                continue;
            }
            if let Some(inner) = item.as_table_like() {
                walk(inner, &path, out);
            }
            if !item.is_table() {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(doc.as_table(), "", &mut out);
    out
}

/// What every setting is when nothing's chosen, as the engine has it: the
/// window shows these and never has numbers of its own.
pub fn usual() -> Value {
    let mut all = model(&DocumentMut::new());
    if let Some(all) = all.as_object_mut() {
        for elsewhere in ["path", "error", "ignored", "contexts", "wheels", "apps", "mine", "changes"] {
            all.remove(elsewhere);
        }
    }
    all
}

/// What a control does in a context: an action text, an intent, a wheel, or a
/// table with words. `None` returns it to the built-in mapping.
pub fn set_control(doc: &mut DocumentMut, context: &str, control: &str, value: Option<&Value>) -> Result<(), String> {
    context_of(context)?;
    if !CONTROLS.contains(&control) {
        return Err(format!("unknown control {control}"));
    }
    match value {
        Some(v) => put(table(doc, &["contexts", context])?, control, toml_of(v)?),
        None => take_out(doc, &["contexts", context, control]),
    }
    Ok(())
}

/// Whether something can be mapped: a key with what's held with it, or a mouse
/// button. The left and right buttons can't be: nobody should be able to take away
/// the click they'd need to put it back.
pub fn mappable(trigger: &str) -> Result<(), String> {
    use nightsky_win::{hotkeys::Hotkey, mouse::Button};
    if Button::parse(trigger).is_some() || Hotkey::parse(trigger).is_some() {
        return Ok(());
    }
    Err(format!("{trigger} can't be mapped"))
}

/// What a key or mouse button does: `scope` says where, with nothing for
/// everywhere, `context:<name>` for a kind of app, or `app:<name>` for one app.
/// `None` takes this mapping away and leaves what's underneath.
pub fn set_mapping(doc: &mut DocumentMut, scope: &str, trigger: &str, value: Option<&Value>) -> Result<(), String> {
    mappable(trigger)?;
    if let Some(name) = scope.strip_prefix("app:") {
        let entry = app_entry(doc, name)?;
        if !entry.get("controls").is_some_and(|c| c.is_table_like()) {
            let mut t = Table::new();
            t.set_dotted(true);
            entry.insert("controls", Item::Table(t));
        }
        let Some(controls) = entry.get_mut("controls").and_then(Item::as_table_like_mut) else { return Err("that app's mappings can't be read".into()) };
        match value {
            Some(v) => put(controls, trigger, toml_of(v)?),
            None => {
                controls.remove(trigger);
            }
        }
        if controls.is_empty() {
            entry.remove("controls");
        }
        return Ok(());
    }
    let path: Vec<&str> = match scope.strip_prefix("context:") {
        Some(context) => {
            context_of(context)?;
            vec!["contexts", context, "controls"]
        }
        None if scope.is_empty() => vec!["controls", "map"],
        None => return Err(format!("unknown place {scope}")),
    };
    match value {
        Some(v) => put(table(doc, &path)?, trigger, toml_of(v)?),
        None => take_out(doc, &[&path[..], &[trigger]].concat()),
    }
    Ok(())
}

/// Every mapping there is, for the Controls page.
fn controls_json(doc: &DocumentMut, config: &Config, defaults: &DocumentMut) -> Value {
    let read = |doc: &DocumentMut, path: &[&str]| -> Value {
        let mut item = doc.as_item();
        for key in path {
            match item.get(key) {
                Some(next) => item = next,
                None => return json!({}),
            }
        }
        item_json(item)
    };
    let mut scoped = serde_json::Map::new();
    for ctx in Context::ALL {
        let mine = read(doc, &["contexts", ctx.key(), "controls"]);
        if mine.as_object().is_some_and(|m| !m.is_empty()) {
            scoped.insert(format!("context:{}", ctx.key()), mine);
        }
    }
    for app in apps_in(doc.get("app")) {
        let name = name_of(&app).unwrap_or_default();
        let mine = app.get("controls").map_or(json!({}), item_json);
        if !name.is_empty() && mine.as_object().is_some_and(|m| !m.is_empty()) {
            scoped.insert(format!("app:{name}"), mine);
        }
    }
    let keys = &config.controls.wheel;
    json!({
        "dial": config.controls.dial,
        "keyboard": config.controls.keyboard,
        "mouse": config.controls.mouse,
        "hold_menu": config.controls.hold_menu,
        "menu_by_holding": config.controls.menu_by_holding,
        "mine": read(doc, &["controls", "map"]),
        "builtin": read(defaults, &["controls", "map"]),
        "scoped": scoped,
        "wheel": { "previous": keys.previous.0, "next": keys.next.0, "pick": keys.pick.0, "back": keys.back.0 },
    })
}

/// A wheel's items: `system`, `power`, or a context's App wheel.
pub fn set_wheel(doc: &mut DocumentMut, which: &str, items: Option<&Value>) -> Result<(), String> {
    let path: Vec<&str> = if context_of(which).is_ok() { vec!["contexts", which] } else { vec!["wheels", which] };
    let key = if path[0] == "contexts" { "wheel" } else { "items" };
    match items {
        Some(v) => put(table(doc, &path)?, key, toml_of(v)?),
        None => take_out(doc, &[&path[..], &[key]].concat()),
    }
    Ok(())
}

/// A list of tables, the apps say, however it's written: an `[[app]]` each, or on a line.
pub fn apps_in(item: Option<&Item>) -> Vec<Table> {
    item.cloned().and_then(|i| i.into_array_of_tables().ok()).map(|a| a.iter().cloned().collect()).unwrap_or_default()
}

/// The same, to change. A list on a line becomes a `[[app]]` each, with all they had.
pub fn apps_mut(doc: &mut DocumentMut) -> Result<&mut ArrayOfTables, String> {
    if !doc.get("app").is_some_and(Item::is_array_of_tables) {
        let apps = match doc.remove("app") {
            None | Some(Item::None) => ArrayOfTables::new(),
            Some(Item::Value(toml_edit::Value::Array(a))) if a.is_empty() => ArrayOfTables::new(),
            Some(other) => other.into_array_of_tables().map_err(|_| "app isn't a list of apps in your settings file")?,
        };
        doc.insert("app", Item::ArrayOfTables(apps));
    }
    doc.get_mut("app").and_then(Item::as_array_of_tables_mut).ok_or_else(|| "app isn't a list of apps in your settings file".into())
}

pub fn name_of(app: &Table) -> Option<&str> {
    app.get("name").and_then(Item::as_str)
}

fn app_entry<'a>(doc: &'a mut DocumentMut, name: &str) -> Result<&'a mut Table, String> {
    let apps = apps_mut(doc)?;
    let found = apps.iter().position(|t| name_of(t) == Some(name));
    let index = match found {
        Some(i) => i,
        None => {
            let mut t = Table::new();
            t.insert("name", toml_edit::value(name));
            apps.push(t);
            apps.len() - 1
        }
    };
    apps.get_mut(index).ok_or_else(|| "it was just put there".into())
}

/// Changes an app entry: its context, how it is matched, or how it does an
/// intent (`intents: { name: value | null }`).
pub fn set_app(doc: &mut DocumentMut, name: &str, changes: &Value) -> Result<(), String> {
    let entry = app_entry(doc, name)?;
    if let Some(ctx) = changes.get("context") {
        match ctx.as_str() {
            Some(c) if !c.is_empty() => {
                context_of(c)?;
                put(entry, "context", c.into());
            }
            _ => {
                entry.remove("context");
            }
        }
    }
    if let Some(m) = changes.get("match") {
        put(entry, "match", toml_of(m)?);
    }
    if let Some(space) = changes.get("space_pauses") {
        match space.as_bool() {
            Some(on) => put(entry, "space_pauses", on.into()),
            None => {
                entry.remove("space_pauses");
            }
        }
    }
    // The keys a player turns its own volume with, and a wheel of its own.
    for key in ["own_volume", "wheel"] {
        match changes.get(key) {
            Some(Value::Null) => {
                entry.remove(key);
            }
            Some(v) => put(entry, key, toml_of(v)?),
            None => {}
        }
    }
    if let Some(Value::Object(intents)) = changes.get("intents") {
        for (intent, v) in intents {
            let has = entry.get("intents").is_some_and(|i| i.is_table_like());
            if v.is_null() {
                if has {
                    if let Some(t) = entry.get_mut("intents").and_then(Item::as_table_like_mut) {
                        t.remove(intent);
                    }
                }
            } else {
                if !has {
                    let mut t = Table::new();
                    t.set_dotted(true);
                    entry.insert("intents", Item::Table(t));
                }
                if let Some(t) = entry.get_mut("intents").and_then(Item::as_table_like_mut) {
                    put(t, intent, toml_of(v)?);
                }
            }
        }
        if entry.get("intents").and_then(Item::as_table_like).is_some_and(|t| t.is_empty()) {
            entry.remove("intents");
        }
    }
    // An entry with only its name left changes nothing: drop it.
    let only_name = entry.iter().all(|(k, _)| k == "name");
    if only_name {
        remove_app(doc, name);
    }
    Ok(())
}

pub fn add_app(doc: &mut DocumentMut, name: &str, exe: &str, context: &str, space_pauses: bool) -> Result<(), String> {
    context_of(context)?;
    let entry = app_entry(doc, name)?;
    let mut m = InlineTable::new();
    m.insert("exe", exe.into());
    put(entry, "match", m.into());
    put(entry, "context", context.into());
    if space_pauses {
        put(entry, "space_pauses", true.into());
    }
    Ok(())
}

fn has_app(doc: &DocumentMut, name: &str) -> bool {
    apps_in(doc.get("app")).iter().any(|t| name_of(t).is_some_and(|n| n.eq_ignore_ascii_case(name)))
}

/// A website, known by words in its tab title. A video or music site counts
/// only while it plays, so a tab left on its front page stays a browser.
pub fn add_site(doc: &mut DocumentMut, title: &str, context: &str) -> Result<(), String> {
    context_of(context)?;
    let title = title.trim();
    if title.is_empty() {
        return Err("Type the words the site shows in its tab title".into());
    }
    if has_app(doc, title) || has_app(&defaults(), title) {
        return Err(format!("Project Night Sky already knows {title}"));
    }
    let entry = app_entry(doc, title)?;
    let mut m = InlineTable::new();
    m.insert("title", title.into());
    m.insert("browser", true.into());
    entry.insert("match", Item::Value(m.into()));
    if matches!(context, "video" | "music") {
        entry.insert("when", toml_edit::value("playing"));
    }
    entry.insert("context", toml_edit::value(context));
    Ok(())
}

/// Drops your entry for an app (a built-in app goes back to its defaults).
pub fn remove_app(doc: &mut DocumentMut, name: &str) {
    if !apps_in(doc.get("app")).iter().any(|t| name_of(t) == Some(name)) {
        return;
    }
    if let Ok(apps) = apps_mut(doc) {
        apps.retain(|t| name_of(t) != Some(name));
        if apps.is_empty() {
            doc.remove("app");
        }
    }
}

/// Forgets where in the file a table stood, so that it's written where it is
/// now among the others, and what's under it right after it.
fn settle(item: &mut Item) {
    match item {
        Item::Table(t) => settle_table(t),
        Item::ArrayOfTables(a) => a.iter_mut().for_each(settle_table),
        _ => {}
    }
}

fn settle_table(t: &mut Table) {
    t.set_position(None);
    t.iter_mut().for_each(|(_, item)| settle(item));
}

/// Puts an app's own table back among the others, at the place it had.
pub fn add_app_table(doc: &mut DocumentMut, mut entry: Table, index: usize) -> Result<(), String> {
    settle_table(&mut entry);
    let apps = apps_mut(doc)?;
    apps.insert(index.min(apps.len()), entry);
    Ok(())
}

/// A setting with what's written around it, and how many come before it.
pub type Place = (toml_edit::Key, Item, usize);

/// Puts a setting back as the file had it, or takes it out.
pub fn set_item(doc: &mut DocumentMut, path: &[String], was: Option<Place>) -> Result<(), String> {
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    let Some((name, mut item, index)) = was else {
        take_out(doc, &path);
        return Ok(());
    };
    let Some((key, parents)) = path.split_last() else { return Ok(()) };
    settle(&mut item);
    let mut above = Some(doc.as_item());
    for parent in parents {
        above = above.and_then(|i| i.get(parent));
    }
    if above.is_some_and(Item::is_value) {
        item = Item::Value(item.into_value().map_err(|_| "that change can't be read any more")?);
    }
    let parent = table(doc, parents)?;
    if let (Some(Item::Value(_)), Item::Value(value)) = (parent.get(key), &item) {
        put(parent, key, value.clone());
        return Ok(());
    }
    parent.remove(key);
    // After the ones that were before it: those that follow go in again.
    let later: Vec<String> = parent.iter().skip(index).map(|(k, _)| k.to_string()).collect();
    let mut again = vec![(name, item)];
    for k in later {
        if let (Some(key), Some(item)) = (parent.key(&k).cloned(), parent.remove(&k)) {
            again.push((key, item));
        }
    }
    for (key, item) in again {
        parent.entry_format(&key).or_insert(item);
    }
    Ok(())
}

/// Writes the fields that aren't what they were into a table, one inside it
/// included, and takes out the ones that are gone. The rest stays as it's written.
fn write_fields(t: &mut dyn TableLike, was: &Value, fields: &serde_json::Map<String, Value>) -> Result<(), String> {
    for (k, v) in fields.iter().filter(|(k, v)| !v.is_null() && was.get(k.as_str()) != Some(*v)) {
        match v {
            Value::Object(inner) => {
                if !t.get(k).is_some_and(Item::is_table_like) {
                    t.insert(k, Item::Table(Table::new()));
                }
                let under = t.get_mut(k).and_then(Item::as_table_like_mut).ok_or("a set's part is a table")?;
                write_fields(under, &was[k.as_str()], inner)?;
            }
            v => put(t, k, toml_of(v)?),
        }
    }
    for k in was.as_object().into_iter().flat_map(|w| w.keys()).filter(|k| fields.get(*k).is_none_or(Value::is_null)) {
        t.remove(k);
    }
    Ok(())
}

/// `[[wallpaper_sets]]`: one table a set, its rotation a table under it. A set
/// that was there keeps its lines, but for what's different. None (or an empty
/// list) takes them all away.
fn set_wallpaper_sets(doc: &mut DocumentMut, value: Option<&Value>) -> Result<(), String> {
    let list = value.and_then(Value::as_array).cloned().unwrap_or_default();
    if list.is_empty() {
        doc.remove("wallpaper_sets");
        return Ok(());
    }
    let name = |s: &Value| s["name"].as_str().map(str::trim).unwrap_or_default().to_string();
    let names: Vec<String> = list.iter().map(name).collect();
    if names.iter().any(String::is_empty) {
        return Err("a set needs a name".into());
    }
    let was = Config::parse(&doc.to_string()).ok().and_then(|c| serde_json::to_value(&c.wallpaper_sets).ok()).unwrap_or_default();
    // Each set there is, by its name; one that's gone may have a new one.
    let mut have: Vec<Option<(Table, Value)>> = apps_in(doc.get("wallpaper_sets")).into_iter().enumerate().map(|(i, t)| Some((t, was[i].clone()))).collect();
    let old: Vec<String> = have.iter().flatten().map(|(_, was)| name(was)).collect();
    let mut sets = ArrayOfTables::new();
    let mut order = Vec::new();
    for (i, s) in list.iter().enumerate() {
        let fields = s.as_object().ok_or("a set is a table")?;
        let from = old.iter().position(|n| *n == names[i]).or_else(|| old.get(i).filter(|n| !names.contains(n)).map(|_| i));
        let (mut t, was) = from.and_then(|i| have[i].take()).unwrap_or_default();
        write_fields(&mut t, &was, fields)?;
        order.push(t.position());
        sets.push(t);
    }
    // Moved about, or one between two: they're written in the order they're in now.
    if order.iter().any(Option::is_none) || !order.is_sorted() {
        sets.iter_mut().for_each(settle_table);
    }
    match doc.get_mut("wallpaper_sets").and_then(Item::as_array_of_tables_mut) {
        Some(there) => *there = sets,
        None => {
            doc.remove("wallpaper_sets");
            doc.insert("wallpaper_sets", Item::ArrayOfTables(sets));
        }
    }
    Ok(())
}

/// A plain setting, e.g. `["island", "clipboard"]` = false; `None` resets it.
pub fn set_value(doc: &mut DocumentMut, path: &[String], value: Option<&Value>) -> Result<(), String> {
    if path == ["wallpaper_sets"] {
        return set_wallpaper_sets(doc, value);
    }
    let (key, parents) = path.split_last().ok_or("empty path")?;
    let parents: Vec<&str> = parents.iter().map(String::as_str).collect();
    match value {
        Some(v) => {
            put(table(doc, &parents)?, key, toml_of(v)?);
        }
        None => take_out(doc, &[&parents[..], &[key]].concat()),
    }
    // Motion took over from Calm wheels: choosing it, Lively included, takes
    // the older switch away, which no longer does anything.
    if path == ["motion", "mode"] {
        take_out(doc, &["island", "calm_wheel"]);
    }
    Ok(())
}

/// Takes the OBS password out of the settings; what it was, if anything.
pub fn take_obs_password(doc: &mut DocumentMut) -> Option<String> {
    let obs = doc.get_mut("integrations")?.get_mut("obs")?.as_table_like_mut()?;
    let password = obs.remove("password")?;
    password.as_str().filter(|p| !p.is_empty()).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_it_came_still_knows_whether_there_is_a_dial() {
        let kept = |before: &str| fresh(before).to_string();
        assert_eq!(fresh("[controls]\ndial = false\n[island]\ndock = false\n").to_string().trim(), "[controls]\ndial = false");
        assert!(Config::parse(&kept("[controls]\ndial = true\n")).unwrap().controls.dial);
        assert_eq!((kept("[island]\ndock = false\n"), kept("not a file [")), (String::new(), String::new()));
    }

    fn mapping_doc() -> DocumentMut {
        "[[app]]\nname = \"Notes\"\nmatch = { exe = \"notes.exe\" }\n".parse().unwrap()
    }

    #[test]
    fn a_mapping_is_saved_where_it_was_asked_for_and_read_back() {
        let mut doc = mapping_doc();
        set_mapping(&mut doc, "", "ctrl+alt+j", Some(&json!("keys:ctrl+c"))).unwrap();
        set_mapping(&mut doc, "context:video", "mouse4", Some(&json!("none"))).unwrap();
        set_mapping(&mut doc, "app:Notes", "ctrl+alt+u", Some(&json!({ "do": "keys:ctrl+v", "label": "Paste" }))).unwrap();
        let text = doc.to_string();
        let config = Config::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        assert!(config.controls.map.contains_key("ctrl+alt+j"));
        assert!(config.controls.map.contains_key("ctrl+alt+shift+space"), "the rest are still there");
        assert!(config.layout(Context::Video).unwrap().controls["mouse4"].is_none());
        assert!(config.apps.iter().find(|a| a.name == "Notes").unwrap().controls.contains_key("ctrl+alt+u"));
        let model = model(&doc);
        assert_eq!(model["controls"]["mine"]["ctrl+alt+j"], json!("keys:ctrl+c"));
        assert_eq!(model["controls"]["scoped"]["context:video"]["mouse4"], json!("none"));
        assert_eq!(model["controls"]["scoped"]["app:Notes"]["ctrl+alt+u"]["label"], json!("Paste"));
        assert_eq!(model["controls"]["builtin"]["mouse4"], json!("side_left_lower"));
    }

    #[test]
    fn taking_a_mapping_away_leaves_no_trace_in_the_file() {
        let mut doc = mapping_doc();
        let before = doc.to_string();
        set_mapping(&mut doc, "", "ctrl+alt+j", Some(&json!("keys:ctrl+c"))).unwrap();
        set_mapping(&mut doc, "", "ctrl+alt+j", None).unwrap();
        set_mapping(&mut doc, "context:video", "mouse4", Some(&json!("none"))).unwrap();
        set_mapping(&mut doc, "context:video", "mouse4", None).unwrap();
        set_mapping(&mut doc, "app:Notes", "mouse5", Some(&json!("none"))).unwrap();
        set_mapping(&mut doc, "app:Notes", "mouse5", None).unwrap();
        assert_eq!(doc.to_string().trim(), before.trim());
    }

    #[test]
    fn the_left_and_right_buttons_can_never_be_mapped() {
        let mut doc = mapping_doc();
        for trigger in ["mouse1", "mouse2", "ctrl+mouse1", "hyper+x", ""] {
            assert!(set_mapping(&mut doc, "", trigger, Some(&json!("keys:a"))).is_err(), "{trigger}");
        }
        assert!(set_mapping(&mut doc, "somewhere", "mouse4", Some(&json!("none"))).is_err());
    }

    #[test]
    fn an_older_file_shows_the_built_in_mappings_and_nothing_of_its_own() {
        let model = model(&mapping_doc());
        assert_eq!(model["controls"]["mine"], json!({}));
        assert_eq!(model["controls"]["dial"], json!(true));
        assert_eq!(model["controls"]["wheel"]["pick"], json!(["enter"]));
    }

    #[test]
    fn the_obs_password_leaves_the_file_and_the_rest_stays() {
        let mut doc: DocumentMut = "[integrations.obs]\nhost = \"10.0.0.2\"\npassword = \"secret\"\n".parse().unwrap();
        assert_eq!(take_obs_password(&mut doc).as_deref(), Some("secret"));
        assert!(!doc.to_string().contains("secret"));
        assert!(doc.to_string().contains("10.0.0.2"));
        assert_eq!(take_obs_password(&mut doc), None);
        assert_eq!(take_obs_password(&mut "".parse().unwrap()), None);
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nightsky-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_file_that_cant_be_read_is_an_error_not_an_empty_document() {
        let dir = temp("read");
        assert!(read(&dir.join("none.toml")).unwrap().to_string().is_empty(), "no file yet is fine");
        let utf16 = dir.join("utf16.toml");
        fs::write(&utf16, [0xFFu8, 0xFE, b'a', 0]).unwrap();
        assert!(read(&utf16).is_err());
        assert!(read(&dir).is_err(), "a folder can't be read either");
    }

    #[test]
    fn restoring_skips_copies_that_dont_load() {
        let dir = temp("good");
        let previous = dir.join("nightsky.toml.previous");
        fs::write(&previous, "not [ toml").unwrap();
        fs::write(dir.join("nightsky-2000-reset.toml"), "[settings]\nhold_ms = 321\n").unwrap();
        fs::write(dir.join("nightsky-3000-reset.toml"), "broken = [").unwrap();
        assert!(last_good(&previous, &dir).unwrap().contains("321"));
    }

    #[test]
    fn only_the_newest_backups_stay() {
        let dir = temp("prune");
        for n in 1000..1030 {
            fs::write(dir.join(format!("nightsky-{n}-reset.toml")), "").unwrap();
        }
        prune(&dir, BACKUPS_KEPT);
        let left = newest_first(&dir);
        assert_eq!(left.len(), BACKUPS_KEPT);
        assert!(left[0].ends_with("nightsky-1029-reset.toml"));
    }

    fn listed() -> Vec<Value> {
        let list: Value = serde_json::from_str(include_str!("../../src/settings.json")).unwrap();
        list["settings"].as_array().unwrap().clone()
    }

    fn at<'a>(model: &'a Value, path: &[String]) -> Option<&'a Value> {
        path.iter().try_fold(model, |v, key| v.get(key))
    }

    /// The window's list says what each control may be set to. The engine has
    /// the last word: every one of them has to be a setting it knows, start at
    /// a value the control can show, and take every value the control offers.
    #[test]
    fn every_control_in_the_list_fits_the_engine() {
        let usual = usual();
        let mut wrong = Vec::new();
        for s in listed() {
            let id = s["id"].as_str().unwrap();
            let path: Vec<String> = id.split('.').map(str::to_string).collect();
            let kind = s["kind"].as_str().unwrap();
            if matches!(kind, "own" | "action") {
                continue;
            }
            // `aim` is a place and a shift under one name.
            if kind == "aim" {
                for (part, value) in [("at", json!("left")), ("shift", json!(-40))] {
                    let path: Vec<String> = path.iter().cloned().chain([part.to_string()]).collect();
                    let mut doc = DocumentMut::new();
                    set_value(&mut doc, &path, Some(&value)).unwrap();
                    if at(&model(&doc), &path) != Some(&value) {
                        wrong.push(format!("{id}.{part} doesn't take {value}"));
                    }
                }
                continue;
            }
            // A style, or a size, is only in the file once there's one of yours.
            let unset = Value::Null;
            let may_be_unset = s["options"].as_array().is_some_and(|o| o.iter().any(|o| o[0] == "" || o[0].is_null()));
            let Some(now) = at(&usual, &path).or(may_be_unset.then_some(&unset)) else {
                wrong.push(format!("{id} isn't a setting"));
                continue;
            };
            let mut takes = |value: &Value| {
                let mut doc = DocumentMut::new();
                set_value(&mut doc, &path, Some(value)).unwrap();
                let saved = model(&doc);
                if !saved["error"].is_null() || saved["ignored"].as_array().is_some_and(|i| !i.is_empty()) {
                    wrong.push(format!("{id} refuses {value}: {} {}", saved["error"], saved["ignored"]));
                } else if let Some(got) = at(&saved, &path)
                    && got != value
                    && got.as_f64().zip(value.as_f64()).is_none_or(|(a, b)| (a - b).abs() > 1e-6)
                {
                    wrong.push(format!("{id} set to {value} reads as {got}"));
                }
            };
            match kind {
                "toggle" => [true, false].iter().for_each(|on| takes(&json!(on))),
                "choice" => s["options"].as_array().unwrap().iter().map(|o| &o[0]).filter(|v| *v != "" && !v.is_null()).for_each(&mut takes),
                "number" => {
                    let scale = s["scale"].as_f64().unwrap_or(1.0);
                    for end in ["min", "max"] {
                        let n = s[end].as_f64().unwrap() * scale;
                        takes(&if n.fract() == 0.0 && scale >= 1.0 { json!(n as i64) } else { json!(n) });
                    }
                }
                "text" => takes(&json!("https://example.com/%s")),
                "time" => takes(&json!("06:30")),
                "colour" => takes(&json!("#2F6FD8")),
                "key" => takes(&json!("ctrl+alt+f9")),
                "apps" => takes(&json!(["notepad.exe"])),
                "folders" => takes(&json!(["D:\\Old"])),
                other => wrong.push(format!("{id} is a {other}, which isn't a kind of control")),
            }
            let shows = match kind {
                "toggle" => now.is_boolean(),
                "choice" => s["options"].as_array().unwrap().iter().any(|o| o[0] == *now || (o[0] == "" && now.is_null()) || o[0].as_f64().is_some_and(|n| Some(n) == now.as_f64() || (now.is_null() && matches!(n as i64, 0 | 100)))),
                "number" => {
                    let scale = s["scale"].as_f64().unwrap_or(1.0);
                    now.as_f64().map_or(s["empty"] == true, |n| (s["min"].as_f64().unwrap() * scale..=s["max"].as_f64().unwrap() * scale).contains(&n))
                }
                _ => true,
            };
            if !shows {
                wrong.push(format!("{id} starts at {now}, which its control can't show"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// Writes what the browser preview runs on. Put the file in `apps/settings/preview`
    /// to use it, and take it out again, since that folder ships.
    #[test]
    #[ignore = "writes a file"]
    fn preview_model() {
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/preview");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("model.json"), model(&DocumentMut::new()).to_string()).unwrap();
        std::fs::write(out.join("usual.json"), usual().to_string()).unwrap();
        // Every theme with its values, dark and light, for looking at the window in each.
        let mut themes = crate::themes::list();
        for t in themes["themes"].as_array_mut().unwrap() {
            let id = t["id"].as_str().unwrap().to_string();
            for (name, mode) in [("dark", nightsky_theme::Mode::Dark), ("light", nightsky_theme::Mode::Light)] {
                let values = |t: nightsky_theme::Theme| json!(t.values().into_iter().collect::<std::collections::BTreeMap<_, _>>());
                let drawn = nightsky_theme::resolve_for(&id, &[], mode).0.turned(mode);
                // And in the colours of a made-up wallpaper.
                t["wall"][name] = values(drawn.with_palette(0x4F7F5B));
                t["in"][name] = values(drawn);
            }
        }
        std::fs::write(out.join("themes.json"), themes.to_string()).unwrap();
    }

    #[test]
    fn an_app_can_have_its_own_volume_or_wheel_and_go_back() {
        let mut doc = DocumentMut::new();
        set_app(&mut doc, "Stremio", &json!({ "own_volume": { "left": "keys:f1", "right": "keys:f2" }, "wheel": ["media:play_pause"] })).unwrap();
        let text = doc.to_string();
        assert!(text.contains("own_volume = {") && text.contains("wheel"), "{text}");
        assert!(Config::parse(&text).unwrap().ignored.is_empty(), "{text}");
        set_app(&mut doc, "Stremio", &json!({ "own_volume": null, "wheel": null })).unwrap();
        assert!(!doc.to_string().contains("own_volume") && !doc.to_string().contains("wheel"), "{doc}");
    }

    #[test]
    fn a_player_you_add_can_take_space_and_be_told_not_to() {
        let mut doc = DocumentMut::new();
        add_app(&mut doc, "Mine", "mine.exe", "video", true).unwrap();
        let config = Config::parse(&doc.to_string()).unwrap();
        assert!(config.apps.iter().any(|a| a.name == "Mine" && a.space_pauses));
        set_app(&mut doc, "Mine", &json!({ "space_pauses": false })).unwrap();
        assert!(doc.to_string().contains("space_pauses = false"));
        set_app(&mut doc, "Mine", &json!({ "space_pauses": null })).unwrap();
        assert!(!doc.to_string().contains("space_pauses"));
    }

    #[test]
    fn a_built_in_player_can_be_told_not_to_take_space() {
        let mut doc = DocumentMut::new();
        set_app(&mut doc, "Stremio", &json!({ "space_pauses": false })).unwrap();
        let stremio = model(&doc)["apps"].as_array().unwrap().iter().find(|a| a["name"] == "Stremio").unwrap().clone();
        assert_eq!(stremio["space_pauses"], json!(false));
        assert_eq!(stremio["builtin_raw"]["space_pauses"], json!(true));
    }

    #[test]
    fn a_site_is_known_by_its_tab_title_and_counts_while_it_plays() {
        let mut doc = DocumentMut::new();
        add_site(&mut doc, " Crunchyroll ", "video").unwrap();
        let config = Config::parse(&doc.to_string()).unwrap();
        let site = config.apps.iter().find(|a| a.name == "Crunchyroll").unwrap();
        assert!(site.matcher.browser);
        assert_eq!(site.matcher.title.as_ref().unwrap().0, ["Crunchyroll"]);
        assert_eq!(site.when, nightsky_engine::When::Playing);
        add_site(&mut doc, "Google Docs", "work").unwrap();
        assert!(Config::parse(&doc.to_string()).unwrap().apps.iter().any(|a| a.name == "Google Docs" && a.when == nightsky_engine::When::Always));
    }

    #[test]
    fn a_site_already_known_or_with_no_words_is_refused() {
        let mut doc = DocumentMut::new();
        assert!(add_site(&mut doc, "youtube", "video").unwrap_err().contains("already knows"));
        assert!(add_site(&mut doc, "  ", "video").is_err());
        add_site(&mut doc, "Crunchyroll", "video").unwrap();
        assert!(add_site(&mut doc, "Crunchyroll", "music").is_err());
    }

    #[test]
    fn motion_is_saved_and_read_back_and_keeps_what_it_doesnt_know() {
        let file = temp("motion").join("nightsky.toml");
        let mode = ["motion".to_string(), "mode".to_string()];
        let mine = "# mine\n[island]\ncalm_wheel = true\nclipboard = false\n\n[motion]\nsomeday = 3\n\n[later]\nthing = \"kept\"\n";
        fs::write(&file, mine).unwrap();
        let mut doc = read(&file).unwrap();
        assert_eq!(model(&doc)["motion"]["mode"], "lively", "an older file's Calm wheels no longer calms everything");
        set_value(&mut doc, &mode, Some(&json!("windows"))).unwrap();
        write_to(&render(&doc), &file).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("mode = \"windows\""), "{text}");
        assert!(!text.contains("calm_wheel"), "the older switch goes: {text}");
        for kept in ["# mine", "clipboard = false", "someday = 3", "thing = \"kept\""] {
            assert!(text.contains(kept), "{kept} is kept: {text}");
        }
        let mut doc = read(&file).unwrap();
        assert_eq!(model(&doc)["motion"]["mode"], "windows");
        assert_eq!(Config::parse(&text).unwrap().motion(), nightsky_engine::Motion::FollowWindows);
        set_value(&mut doc, &mode, Some(&json!("calm"))).unwrap();
        assert_eq!(model(&doc)["motion"]["mode"], "calm");
        // Lively is the usual, so choosing it leaves no mode behind.
        set_value(&mut doc, &mode, None).unwrap();
        write_to(&render(&doc), &file).unwrap();
        let doc = read(&file).unwrap();
        assert_eq!(model(&doc)["motion"]["mode"], "lively");
        assert!(!doc.to_string().contains("mode ="), "{doc}");
        assert!(doc.to_string().contains("someday = 3") && doc.to_string().contains("thing = \"kept\""));
        assert_eq!(model(&doc)["motion"]["windows_animates"], nightsky_win::effects::animates());
    }

    #[test]
    fn window_effects_are_saved_and_read_back_as_the_daemon_reads_them() {
        let mut doc = DocumentMut::new();
        let motion = model(&doc)["motion"].clone();
        assert_eq!((motion["minimize"].as_str(), motion["close"].as_str()), (Some("genie"), Some("dissolve")));
        assert_eq!((motion["minimize_ms"].as_u64(), motion["close_ms"].as_u64(), motion["dust"].as_u64(), motion["snap"].as_u64()), (Some(360), Some(630), Some(5), Some(25)));
        assert_eq!(motion["glide"], true);
        assert_eq!((motion["snap_keys"].clone(), motion["snap_resize"].clone(), motion["snap_outline"].clone(), motion["slide_snap"].clone(), motion["slowdown"].as_u64()), (json!(["alt"]), json!(true), json!(true), json!(true), Some(9)));
        assert_eq!((motion["morph"].as_str(), motion["open"].as_str(), motion["switch"].as_str()), (Some("morph"), Some("rise"), Some("arrive")));
        assert_eq!((motion["morph_ms"].as_u64(), motion["open_ms"].as_u64(), motion["switch_ms"].as_u64()), (Some(250), Some(200), Some(200)));
        let path = |key: &str| ["motion".to_string(), key.to_string()];
        for (key, value) in [("minimize", json!("scale")), ("close", json!("off")), ("minimize_ms", json!(500)), ("close_ms", json!(9000)), ("dust", json!(8)), ("glide", json!(false)), ("snap", json!(0)), ("morph", json!("off")), ("open", json!("off")), ("switch", json!("off")), ("morph_ms", json!(5000)), ("open_ms", json!(300)), ("switch_ms", json!(150)), ("snap_keys", json!(["ctrl", "shift"])), ("snap_resize", json!(false)), ("snap_outline", json!(false)), ("slide_snap", json!(false)), ("slowdown", json!(99))] {
            set_value(&mut doc, &path(key), Some(&value)).unwrap();
        }
        let config = Config::parse(&doc.to_string()).unwrap();
        assert!(config.ignored.is_empty(), "{:?}", config.ignored);
        assert_eq!((config.motion.minimize_effect(), config.motion.close_effect()), (nightsky_engine::MinimizeEffect::Scale, nightsky_engine::CloseEffect::Off));
        let motion = model(&doc)["motion"].clone();
        assert_eq!((motion["minimize"].as_str(), motion["close"].as_str()), (Some("scale"), Some("off")));
        assert_eq!(motion["close_ms"], 2000, "kept to what the daemon plays");
        assert_eq!((motion["minimize_ms"].as_u64(), motion["dust"].as_u64(), motion["snap"].as_u64()), (Some(500), Some(8), Some(0)));
        assert_eq!(motion["glide"], false);
        assert_eq!((motion["snap_keys"].clone(), motion["snap_resize"].clone(), motion["snap_outline"].clone(), motion["slide_snap"].clone()), (json!(["ctrl", "shift"]), json!(false), json!(false), json!(false)));
        assert_eq!(motion["slowdown"], 30, "kept to what the daemon plays");
        assert_eq!(config.motion.snap_off_keys(), (true, false, true));
        assert_eq!((motion["morph"].as_str(), motion["open"].as_str(), motion["switch"].as_str()), (Some("off"), Some("off"), Some("off")));
        assert_eq!((motion["morph_ms"].as_u64(), motion["open_ms"].as_u64(), motion["switch_ms"].as_u64()), (Some(800), Some(300), Some(150)), "kept to what the daemon plays");
        for (key, value) in [("close", json!("shatter")), ("minimize", json!("swell"))] {
            set_value(&mut doc, &path(key), Some(&value)).unwrap();
        }
        assert_eq!((model(&doc)["motion"]["minimize"].as_str(), model(&doc)["motion"]["close"].as_str()), (Some("swell"), Some("shatter")));
        // The usual leaves nothing behind.
        set_value(&mut doc, &path("minimize"), None).unwrap();
        assert!(!doc.to_string().contains("minimize ="), "{doc}");
        assert_eq!(model(&doc)["motion"]["minimize"], "genie");
    }

    #[test]
    fn the_docks_settings_are_saved_and_read_back_as_the_daemon_reads_them() {
        let mut doc = DocumentMut::new();
        let dock = model(&doc)["dock"].clone();
        assert_eq!((dock["hide"].as_str(), dock["middle"].as_str(), dock["group"].as_str()), (Some("maximized"), Some("new"), Some("all")));
        assert_eq!((dock["height"].as_u64(), dock["icon"].as_u64(), dock["cell"].as_u64(), dock["magnify"].as_u64(), dock["asked_hide_ms"].as_u64()), (Some(50), Some(28), Some(46), Some(124), Some(1500)));
        assert_eq!(dock["hide_except"], json!([]));
        let path = |key: &str| ["dock".to_string(), key.to_string()];
        let set = [
            ("hide", json!("touches")),
            ("hide_for", json!("any")),
            ("hide_each_screen", json!(false)),
            ("hide_snapped", json!(true)),
            ("hide_except", json!(["vlc", r"C:\Tools\mpv.exe"])),
            ("task_view_shows", json!(false)),
            ("hide_wait_ms", json!(120)),
            ("asked_hide_ms", json!(0)),
            ("middle", json!("close")),
            ("ctrl_middle_ends", json!(true)),
            ("app_volume", json!(false)),
            ("group", json!("front")),
            ("height", json!(64)),
            ("icon", json!(40)),
            ("cell", json!(60)),
            ("magnify", json!(160)),
            ("reach", json!(120)),
            ("curve", json!("cosine")),
            ("spacing", json!(50)),
            ("breathe", json!(true)),
            ("smoothing", json!("off")),
            ("magnify_parts", json!("apps")),
            ("hop", json!(0)),
            ("wallpaper", json!(false)),
        ];
        for (key, value) in &set {
            set_value(&mut doc, &path(key), Some(value)).unwrap();
        }
        let config = Config::parse(&doc.to_string()).unwrap();
        assert!(config.ignored.is_empty(), "{:?}", config.ignored);
        let d = &config.dock;
        assert_eq!((d.hide_mode(), d.front_only(), d.asked_for(), d.middle_click(), d.group_close()), (nightsky_engine::DockHide::Touches, false, None, nightsky_engine::DockMiddle::Close, nightsky_engine::DockGroup::Front));
        assert_eq!((d.bar(), d.icon_side(), d.cell_width(), d.hop_dips(), d.start_swells()), (64.0, 40.0, 60.0, 0.0, false));
        assert_eq!(d.hide_except, vec!["vlc".to_string(), r"C:\Tools\mpv.exe".to_string()]);
        let dock = model(&doc)["dock"].clone();
        for (key, value) in &set {
            assert_eq!(&dock[key], value, "{key}");
        }
        // Back as it came leaves nothing behind.
        for (key, _) in &set {
            set_value(&mut doc, &path(key), None).unwrap();
        }
        assert!(!doc.to_string().contains("[dock]"), "{doc}");
    }

    #[test]
    fn the_model_shows_whether_the_dock_keeps_the_taskbar() {
        let mut doc = DocumentMut::new();
        assert_eq!(model(&doc)["island"]["dock_keeps_taskbar"], false);
        set_value(&mut doc, &["island".into(), "dock_keeps_taskbar".into()], Some(&json!(true))).unwrap();
        assert_eq!(model(&doc)["island"]["dock_keeps_taskbar"], true);
    }

    #[test]
    fn start_settings_are_written_read_back_and_reset_without_a_trace() {
        let path = |p: &[&str]| p.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut doc: DocumentMut = "# mine\n".parse().unwrap();
        let m = model(&doc);
        assert_eq!(m["start"]["button"], "nightsky", "the dock's Start opens Project Night Sky's");
        assert_eq!((m["start"]["web_search"].as_bool(), m["start"]["close_after_s"].as_u64()), (Some(true), Some(45)));
        assert_eq!(m["start"]["web_address"], nightsky_engine::WEB_ADDRESS);
        assert_eq!((m["start"]["lively_on_battery"].as_bool(), m["start"]["win_key"].as_bool()), (Some(false), Some(true)), "the Win key opens Project Night Sky's Start by default");
        assert_eq!(m["start"]["clipboard"], false, "the clipboard history is off");
        assert_eq!(m["start"]["win_n"], true, "Win+N opens the clock's panel by default");
        assert_eq!(m["start"]["sections"]["weather"], true);
        let edits: [(&[&str], Value); 11] = [
            (&["start", "button"], json!("windows")),
            (&["start", "files"], json!(false)),
            (&["start", "files_off"], json!(["E:\\Games", "D:\\Old backups"])),
            (&["start", "win_key"], json!(false)),
            (&["start", "win_n"], json!(false)),
            (&["start", "web_search"], json!(false)),
            (&["start", "web_address"], json!("https://duckduckgo.com/?q=%s")),
            (&["start", "close_after_s"], json!(120)),
            (&["start", "lively_on_battery"], json!(true)),
            (&["start", "clipboard"], json!(true)),
            (&["start", "sections", "weather"], json!(false)),
        ];
        for (at, value) in &edits {
            set_value(&mut doc, &path(at), Some(value)).unwrap();
        }
        let text = doc.to_string();
        let config = Config::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        assert!(config.ignored.is_empty(), "{:?}", config.ignored);
        assert_eq!(config.start.button(), nightsky_engine::StartButton::Windows);
        assert!(!config.start.web_search && config.start.lively_on_battery && config.start.clipboard && !config.start.sections.weather);
        assert!(!config.start.win_key && !config.start.win_n, "switched off, they stay off");
        assert!(!config.start.files && config.start.files_off == ["E:\\Games", "D:\\Old backups"]);
        assert_eq!(config.start.close_after_s, 120);
        let m = model(&doc);
        for (at, value) in &edits {
            let shown = at[1..].iter().fold(&m["start"], |v, k| &v[*k]);
            assert_eq!(shown, value, "{at:?}");
        }
        for (at, _) in &edits {
            set_value(&mut doc, &path(at), None).unwrap();
        }
        assert_eq!(doc.to_string().trim(), "# mine");
        assert_eq!(model(&doc)["start"]["button"], "nightsky");
        assert_eq!(model(&doc)["start"]["win_key"], true, "switched on again, it's the default");
        assert_eq!(model(&doc)["start"]["win_n"], true);
    }

    #[test]
    fn quick_look_is_on_until_its_switched_off() {
        let at: Vec<String> = vec!["quick_look".into(), "on".into()];
        let mut doc: DocumentMut = "# mine\n".parse().unwrap();
        assert_eq!(model(&doc)["quick_look"]["on"], true);
        set_value(&mut doc, &at, Some(&json!(false))).unwrap();
        let config = Config::parse(&doc.to_string()).unwrap();
        assert!(!config.quick_look.on && config.ignored.is_empty());
        assert_eq!(model(&doc)["quick_look"]["on"], false);
        set_value(&mut doc, &at, None).unwrap();
        assert_eq!(doc.to_string().trim(), "# mine");
    }

    #[test]
    fn the_switchers_rows_are_written_read_back_and_reset() {
        let path = |p: &[&str]| p.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut doc: DocumentMut = "# mine\n".parse().unwrap();
        let m = model(&doc);
        assert_eq!((&m["switcher"]["win_tab"], &m["switcher"]["sticky"], &m["switcher"]["desktops"], &m["switcher"]["background"]), (&json!(false), &json!(false), &json!("this"), &json!("style")), "as it always was");
        assert_eq!((&m["switcher"]["mouse"], &m["switcher"]["close"], &m["switcher"]["max_windows"]), (&json!(true), &json!(true), &json!(0)));
        let edits: [(&[&str], Value); 12] = [
            (&["switcher", "same_app"], json!(false)),
            (&["switcher", "same_app_key"], json!("KeyQ")),
            (&["switcher", "win_tab_shows"], json!("switcher")),
            (&["switcher", "corner"], json!("top-left")),
            (&["switcher", "corner_wait_ms"], json!(400)),
            (&["switcher", "win_tab"], json!(true)),
            (&["switcher", "sticky"], json!(true)),
            (&["switcher", "desktops"], json!("all")),
            (&["switcher", "this_screen"], json!(true)),
            (&["switcher", "exclude"], json!(["notes.exe", "Made.Up.App"])),
            (&["switcher", "max_windows"], json!(12)),
            (&["switcher", "background"], json!("dim")),
        ];
        for (at, value) in &edits {
            set_value(&mut doc, &path(at), Some(value)).unwrap();
        }
        let text = doc.to_string();
        let config = Config::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        assert!(config.ignored.is_empty(), "{:?}", config.ignored);
        let s = &config.switcher;
        assert!(s.win_tab && s.sticky && s.this_screen);
        assert_eq!((s.desktops(), s.background(), s.most()), (nightsky_engine::SwitchDesktops::All, nightsky_engine::SwitchBackground::Dim, Some(12)));
        assert_eq!(s.exclude, ["notes.exe", "Made.Up.App"]);
        assert_eq!((s.same_app_scan(), s.same_app_key.as_str(), s.win_tab_overview(), s.corner(), s.corner_wait()), (None, "KeyQ", false, Some((false, false)), 400), "off takes no key");
        let m = model(&doc);
        for (at, value) in &edits {
            let shown = at[1..].iter().fold(&m[at[0]], |v, k| &v[*k]);
            assert_eq!(shown, value, "{at:?}");
        }
        for (at, _) in &edits {
            set_value(&mut doc, &path(at), None).unwrap();
        }
        assert_eq!(doc.to_string().trim(), "# mine");
    }

    #[test]
    fn desk_widgets_are_written_and_read_back() {
        let mut doc: DocumentMut = "# mine\n".parse().unwrap();
        let m = model(&doc);
        assert_eq!((&m["desk"]["on"], &m["desk"]["widgets"], &m["desk"]["hours"]), (&json!(true), &json!(["clock"]), &json!("auto")));
        set_value(&mut doc, &["desk".into(), "seconds".into()], Some(&json!(true))).unwrap();
        set_value(&mut doc, &["desk".into(), "styles".into(), "clock".into()], Some(&json!("poster"))).unwrap();
        set_value(&mut doc, &["desk".into(), "widgets".into()], Some(&json!(["clock", "weather"]))).unwrap();
        let config = Config::parse(&doc.to_string()).unwrap();
        assert!(config.desk.seconds);
        assert_eq!(config.desk.styles.get("clock").map(String::as_str), Some("poster"));
        assert_eq!(config.desk.shown(), ["clock", "weather"]);
        assert_eq!(model(&doc)["desk"]["styles"]["clock"], json!("poster"));
        for key in ["seconds", "styles", "widgets"] {
            set_value(&mut doc, &["desk".into(), key.into()], None).unwrap();
        }
        assert_eq!(doc.to_string().trim(), "# mine");
    }

    #[test]
    fn wallpaper_sets_and_video_are_written_whole_and_read_back() {
        let mut doc: DocumentMut = "[launch]\nwallpaper_minutes = 30\n".parse().unwrap();
        let m = model(&doc);
        assert_eq!(m["wallpaper_sets"], json!([]));
        assert_eq!((&m["wallpaper_video"]["sound"], &m["wallpaper_video"]["fit"], &m["wallpaper_video"]["previews"]), (&json!(false), &json!("fill"), &json!(true)));
        let sets = json!([
            { "name": "Calm", "folders": ["D:\\Walls\\Calm"], "subfolders": false, "tags": ["blue", "video"], "items": ["we:123"], "exclude": [],
              "rotation": { "when": "time-of-day", "minutes": 30, "at": "07:00", "order": "in-order", "screens": "each",
                            "times": { "morning": "05:30", "day": "10:00", "evening": "18:00", "night": "22:00" }, "period_sets": { "night": "Dark" }, "light_set": "", "dark_set": "" } },
            { "name": "Dark", "rotation": { "when": "minutes", "minutes": 15 } }
        ]);
        set_value(&mut doc, &["wallpaper_sets".into()], Some(&sets)).unwrap();
        set_value(&mut doc, &["wallpaper_video".into(), "sound".into()], Some(&json!(true))).unwrap();
        set_value(&mut doc, &["wallpaper_video".into(), "fit".into()], Some(&json!("fit"))).unwrap();
        let text = doc.to_string();
        assert!(text.contains("[[wallpaper_sets]]") && text.contains("[wallpaper_sets.rotation]"), "{text}");
        let config = Config::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        assert_eq!(config.wallpaper_sets.len(), 2);
        let calm = &config.wallpaper_sets[0];
        assert_eq!((calm.name.as_str(), calm.subfolders, calm.items.as_slice()), ("Calm", false, &["we:123".to_string()][..]));
        assert_eq!(calm.rotation.when, nightsky_engine::wall_config::When::TimeOfDay);
        assert_eq!((calm.rotation.times.morning.as_str(), calm.rotation.period_sets.get("night").map(String::as_str)), ("05:30", Some("Dark")));
        assert_eq!(config.wallpaper_sets[1].rotation.minutes, 15);
        assert!(config.wallpaper_sets[1].subfolders, "a key left out keeps its default");
        assert!(config.wallpaper_video.sound);
        assert_eq!(model(&doc)["wallpaper_sets"][1]["name"], json!("Dark"));
        // A set with no name is refused; none at all takes the tables away.
        assert!(set_value(&mut doc, &["wallpaper_sets".into()], Some(&json!([{ "name": " " }]))).is_err());
        set_value(&mut doc, &["wallpaper_sets".into()], Some(&json!([]))).unwrap();
        assert!(!doc.to_string().contains("wallpaper_sets"));
        assert_eq!(Config::parse(&doc.to_string()).unwrap().launch.wallpaper_minutes, 30, "the rest stays");
    }

    #[test]
    fn the_wallpaper_rows_are_written_read_back_and_reset() {
        let path = |p: &[&str]| p.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut doc: DocumentMut = "# mine\n".parse().unwrap();
        let m = model(&doc);
        assert_eq!((&m["wallpaper"]["transition"], &m["wallpaper"]["picker"], &m["wallpaper"]["duration"], &m["wallpaper"]["origin"]), (&json!(null), &json!(null), &json!(1.0), &json!("auto")), "the theme's own");
        assert_eq!((&m["wallpaper"]["screens"], &m["wallpaper"]["battery"], &m["wallpaper"]["exact"]), (&json!("alike"), &json!(true), &json!("auto")));
        let edits: [(&[&str], Value); 9] = [
            (&["wallpaper", "transition"], json!("random")),
            (&["wallpaper", "transitions"], json!(["iris", "hive"])),
            (&["wallpaper", "duration"], json!(1.5)),
            (&["wallpaper", "origin"], json!("pointer")),
            (&["wallpaper", "picker"], json!("coverflow")),
            (&["wallpaper", "fit"], json!("fit")),
            (&["wallpaper", "fill"], json!("#202020")),
            (&["wallpaper", "battery"], json!(false)),
            (&["wallpaper", "exact"], json!("never")),
        ];
        for (at, value) in &edits {
            set_value(&mut doc, &path(at), Some(value)).unwrap();
        }
        let text = doc.to_string();
        let config = Config::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        assert!(config.ignored.is_empty(), "{:?}", config.ignored);
        let w = &config.wallpaper;
        assert_eq!((w.transition.as_deref(), w.picker.as_deref(), w.fit.as_deref(), w.fill.as_deref()), (Some("random"), Some("coverflow"), Some("fit"), Some("#202020")));
        assert_eq!((w.duration, w.origin.as_str(), w.battery, w.exact.as_str()), (1.5, "pointer", false, "never"));
        let m = model(&doc);
        for (at, value) in &edits {
            assert_eq!(&m[at[0]][at[1]], value, "{at:?}");
        }
        for (at, _) in &edits {
            set_value(&mut doc, &path(at), None).unwrap();
        }
        assert_eq!(doc.to_string().trim(), "# mine");
    }

    #[test]
    fn where_panels_and_start_stand_is_written_read_back_and_reset() {
        let path = |p: &[&str]| p.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut doc: DocumentMut = "# mine
".parse().unwrap();
        let m = model(&doc);
        assert_eq!((&m["panels"]["quick"]["at"], &m["panels"]["quick"]["shift"]), (&json!("part"), &json!(0)), "over its part, as before");
        assert_eq!((&m["start"]["at"], &m["start"]["shift"], &m["start"]["win_a"]), (&json!("part"), &json!(0), &json!(true)));
        let edits: [(&[&str], Value); 5] = [
            (&["panels", "quick", "at"], json!("right")),
            (&["panels", "quick", "shift"], json!(-16)),
            (&["panels", "calendar", "at"], json!("centre")),
            (&["start", "at"], json!("left")),
            (&["start", "win_a"], json!(false)),
        ];
        for (at, value) in &edits {
            set_value(&mut doc, &path(at), Some(value)).unwrap();
        }
        let text = doc.to_string();
        let config = Config::parse(&text).unwrap_or_else(|e| panic!("{e}
{text}"));
        assert!(config.ignored.is_empty(), "{:?}", config.ignored);
        assert_eq!(config.panels.quick, nightsky_engine::Aim { at: nightsky_engine::Along::Right, shift: -16 });
        assert_eq!(config.panels.calendar.at, nightsky_engine::Along::Centre);
        assert_eq!(config.start.at, nightsky_engine::Along::Left);
        assert!(!config.start.win_a);
        let m = model(&doc);
        for (at, value) in &edits {
            let shown = at[1..].iter().fold(&m[at[0]], |v, k| &v[*k]);
            assert_eq!(shown, value, "{at:?}");
        }
        for (at, _) in &edits {
            set_value(&mut doc, &path(at), None).unwrap();
        }
        assert_eq!(doc.to_string().trim(), "# mine");
    }

    #[test]
    fn the_pointers_switch_is_on_until_turned_off() {
        let path = ["appearance".to_string(), "pointers".to_string()];
        let mut doc = DocumentMut::new();
        assert_eq!(model(&doc)["appearance"]["pointers"], true);
        set_value(&mut doc, &path, Some(&json!(false))).unwrap();
        assert!(doc.to_string().contains("pointers = false"), "{doc}");
        assert_eq!(model(&doc)["appearance"]["pointers"], false);
        set_value(&mut doc, &path, None).unwrap();
        assert!(!doc.to_string().contains("pointers"), "{doc}");
        assert_eq!(model(&doc)["appearance"]["pointers"], true);
    }

    #[test]
    fn the_model_covers_every_context_and_wheel() {
        let m = model(&DocumentMut::new());
        // `NIGHTSKY_PREVIEW_MODEL=<file>` writes it for the browser preview.
        if let Some(file) = std::env::var_os("NIGHTSKY_PREVIEW_MODEL") {
            fs::write(file, serde_json::to_string_pretty(&m).unwrap()).unwrap();
        }
        assert!(m["error"].is_null(), "{}", m["error"]);
        assert_eq!(m["contexts"].as_array().unwrap().len(), 5);
        let video = &m["contexts"][0];
        assert_eq!(video["controls"].as_array().unwrap().len(), 10);
        let main = video["controls"].as_array().unwrap().iter().find(|c| c["control"] == "top_middle").unwrap();
        assert_eq!(main["label"], "Full screen");
        assert_eq!(main["custom"], false);
        assert_eq!(m["wheels"]["system"]["items"].as_array().unwrap().len(), 9);
        assert!(m["apps"].as_array().unwrap().iter().any(|a| a["name"] == "VLC" && a["builtin"] == true));
        assert_eq!(m["launch"]["steam"], true);
    }

    #[test]
    fn launch_lists_are_written_as_plain_lists() {
        let mut doc: DocumentMut = "".parse().unwrap();
        let apps = json!([{ "name": "Venuta", "path": "shell:AppsFolder\\app.venuta.desktop" }]);
        set_value(&mut doc, &["launch".into(), "apps".into()], Some(&apps)).unwrap();
        set_value(&mut doc, &["launch".into(), "wallpaper_minutes".into()], Some(&json!(60))).unwrap();
        let config = Config::parse(&doc.to_string()).unwrap();
        assert_eq!(config.launch.apps[0].name, "Venuta");
        assert_eq!(config.launch.wallpaper_minutes, 60);
        assert!(config.launch.steam, "untouched launch settings keep their defaults");
    }

    #[test]
    fn edits_write_only_changes_and_reset_cleanly() {
        let mut doc: DocumentMut = "# mine\n".parse().unwrap();
        set_control(&mut doc, "work", "top_middle", Some(&json!({ "do": "mic:toggle", "label": "Mic", "icon": "mic" }))).unwrap();
        set_app(&mut doc, "VLC", &json!({ "intents": { "back": "keys:shift+left" } })).unwrap();
        set_value(&mut doc, &["island".into(), "clipboard".into()], Some(&json!(false))).unwrap();
        add_app(&mut doc, "My player", "mine.exe", "video", false).unwrap();
        let text = doc.to_string();
        assert!(text.contains("# mine"));
        let c = Config::parse(&text).unwrap();
        assert!(!c.island.clipboard);
        assert_eq!(c.apps.iter().find(|a| a.name == "VLC").unwrap().intents["back"].target, Target::Action(Action::parse("keys:shift+left").unwrap()));
        let m = model(&doc);
        let work = m["contexts"].as_array().unwrap().iter().find(|c| c["key"] == "work").unwrap();
        let main = work["controls"].as_array().unwrap().iter().find(|c| c["control"] == "top_middle").unwrap();
        assert_eq!((main["label"].as_str(), main["custom"].as_bool()), (Some("Mic"), Some(true)));
        // Resets leave nothing behind.
        set_control(&mut doc, "work", "top_middle", None).unwrap();
        set_app(&mut doc, "VLC", &json!({ "intents": { "back": null } })).unwrap();
        set_value(&mut doc, &["island".into(), "clipboard".into()], None).unwrap();
        remove_app(&mut doc, "My player");
        assert_eq!(doc.to_string().trim(), "# mine");
    }

    #[test]
    fn resetting_the_last_change_keeps_the_explanation() {
        let mut doc: DocumentMut = nightsky_engine::STARTER.parse().unwrap();
        set_control(&mut doc, "video", "knob_turn", Some(&json!("volume:playing"))).unwrap();
        let mut doc: DocumentMut = render(&doc).parse().unwrap();
        set_control(&mut doc, "video", "knob_turn", None).unwrap();
        let text = render(&doc);
        assert_eq!(text, format!("{}\n", nightsky_engine::STARTER.trim_end()));
        // Saving twice never doubles it.
        let again: DocumentMut = text.parse().unwrap();
        assert_eq!(render(&again), text);
    }

    #[test]
    fn the_starter_explanation_stays_on_top() {
        let mut doc: DocumentMut = nightsky_engine::STARTER.parse().unwrap();
        set_value(&mut doc, &["island".into(), "clipboard".into()], Some(&json!(false))).unwrap();
        let text = render(&doc);
        assert!(text.starts_with("# Project Night Sky:"), "{text}");
        assert!(text.trim_end().ends_with("clipboard = false"), "{text}");
        Config::parse(&text).unwrap();
    }

    #[test]
    fn wheels_can_be_replaced_and_restored() {
        let mut doc = DocumentMut::new();
        set_wheel(&mut doc, "system", Some(&json!([{ "do": "keys:win+e", "label": "Files", "icon": "folder" }, "mic:toggle"]))).unwrap();
        set_wheel(&mut doc, "video", Some(&json!(["@captions", "@speed"]))).unwrap();
        let c = Config::parse(&doc.to_string()).unwrap();
        assert_eq!(c.wheels["system"].items.len(), 2);
        assert_eq!(c.layout(Context::Video).unwrap().wheel.len(), 2);
        set_wheel(&mut doc, "system", None).unwrap();
        set_wheel(&mut doc, "video", None).unwrap();
        assert_eq!(doc.to_string().trim(), "");
    }
}
