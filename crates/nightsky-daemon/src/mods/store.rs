//! `nightsky.store`: a mod's own values, kept in
//! `%LOCALAPPDATA%\Project Night Sky\mods\<id>\store.json`, written by the daemon only, 2 s
//! after the last change and when the mod stops. Not settings: Settings never
//! shows it and an export doesn't take it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use mlua::{Lua, Value as LuaValue};
use serde_json::{Map, Value};

/// The most a mod's store may hold, written as JSON.
pub const MOST_BYTES: usize = 256 * 1024;
/// How deep tables in it may go.
pub const MOST_DEPTH: usize = 8;
/// Written this long after the last change.
pub const WRITE_AFTER: Duration = Duration::from_secs(2);
const MOST_KEY: usize = 200;

pub struct Store {
    /// None: kept in memory only (a mod whose folder can't be made).
    path: Option<PathBuf>,
    values: Map<String, Value>,
    bytes: usize,
    changed: Option<Instant>,
}

impl Store {
    /// Reads what was kept. A file that's broken or too big starts empty, said in the log.
    pub fn open(path: Option<PathBuf>) -> Self {
        let read = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let values = match read.as_deref().map(serde_json::from_str::<Value>) {
            Some(Ok(Value::Object(map))) if serde_json::to_string(&map).is_ok_and(|s| s.len() <= MOST_BYTES) => map,
            Some(_) => {
                crate::log::warn(format!("mod store {} was unreadable or too big; it starts empty", path.as_ref().map(|p| p.display().to_string()).unwrap_or_default()));
                Map::new()
            }
            None => Map::new(),
        };
        let bytes = serde_json::to_string(&values).map_or(2, |s| s.len());
        Self { path, values, bytes, changed: None }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn keys(&self) -> Vec<String> {
        self.values.keys().cloned().collect()
    }

    /// Keeps `value` under `key`, or takes the key away. Past the size cap
    /// nothing changes and it says so.
    pub fn set(&mut self, key: &str, value: Option<Value>, now: Instant) -> Result<(), String> {
        if key.is_empty() || key.chars().count() > MOST_KEY {
            return Err(format!("a key is 1 to {MOST_KEY} characters"));
        }
        let old = match value {
            Some(v) => self.values.insert(key.to_string(), v),
            None => self.values.remove(key),
        };
        let bytes = serde_json::to_string(&self.values).map_or(usize::MAX, |s| s.len());
        if bytes > MOST_BYTES {
            match old {
                Some(v) => self.values.insert(key.to_string(), v),
                None => self.values.remove(key),
            };
            return Err(format!("the store would hold {} KB; a mod keeps at most {} KB", bytes / 1024, MOST_BYTES / 1024));
        }
        self.bytes = bytes;
        self.changed = Some(now);
        Ok(())
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// When it's to be written, if something changed.
    pub fn due(&self) -> Option<Instant> {
        self.changed.map(|at| at + WRITE_AFTER)
    }

    /// Writes it if it changed: to a new file, then over the old, so a crash
    /// mid-write leaves the last good one.
    pub fn write(&mut self) {
        if self.changed.take().is_none() {
            return;
        }
        let Some(path) = &self.path else { return };
        let text = serde_json::to_string(&self.values).unwrap_or_else(|_| "{}".into());
        let fresh = path.with_extension("json.new");
        let done = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&fresh, text)).and_then(|_| std::fs::rename(&fresh, path));
        if let Err(e) = done {
            crate::log::warn(format!("mod store {} not written: {e}", path.display()));
        }
    }
}

/// A Luau value as JSON: nil, booleans, finite numbers, text, and tables of
/// them (a list from 1 up, or text keys), at most [`MOST_DEPTH`] deep.
pub fn to_json(v: &LuaValue, depth: usize) -> Result<Value, String> {
    if depth > MOST_DEPTH {
        return Err(format!("tables nest at most {MOST_DEPTH} deep"));
    }
    Ok(match v {
        LuaValue::Nil => Value::Null,
        LuaValue::Boolean(b) => Value::Bool(*b),
        LuaValue::Integer(n) => Value::from(*n),
        // Whole numbers are kept as whole numbers.
        LuaValue::Number(n) if n.is_finite() && n.fract() == 0.0 && n.abs() < 9.0e15 => Value::from(*n as i64),
        LuaValue::Number(n) if n.is_finite() => serde_json::Number::from_f64(*n).map_or(Value::Null, Value::Number),
        LuaValue::Number(_) => return Err("numbers are finite".into()),
        LuaValue::String(s) => Value::String(s.to_str().map_err(|e| e.to_string())?.to_string()),
        LuaValue::Table(t) => {
            let len = t.raw_len();
            let mut count = 0usize;
            let mut map = Map::new();
            let mut list = vec![Value::Null; len];
            let mut text_keys = false;
            for pair in t.clone().pairs::<LuaValue, LuaValue>() {
                let (k, item) = pair.map_err(|e| e.to_string())?;
                count += 1;
                let item = to_json(&item, depth + 1)?;
                match k {
                    LuaValue::Integer(i) if i >= 1 && (i as usize) <= len => list[i as usize - 1] = item,
                    LuaValue::Number(n) if n.fract() == 0.0 && n >= 1.0 && (n as usize) <= len => list[n as usize - 1] = item,
                    LuaValue::String(s) => {
                        text_keys = true;
                        map.insert(s.to_str().map_err(|e| e.to_string())?.to_string(), item);
                    }
                    _ => return Err("a table's keys are text, or a list's 1, 2, 3…".into()),
                }
            }
            match (text_keys, len) {
                (false, _) if count == len => Value::Array(list),
                (true, 0) => Value::Object(map),
                _ => return Err("a table is either a list or has text keys, not both".into()),
            }
        }
        _ => return Err(format!("a {} can't be kept", v.type_name())),
    })
}

/// JSON back as Luau. Numbers come back as numbers; lists from 1.
pub fn to_lua(lua: &Lua, v: &Value) -> mlua::Result<LuaValue> {
    Ok(match v {
        Value::Null => LuaValue::Nil,
        Value::Bool(b) => LuaValue::Boolean(*b),
        Value::Number(n) => LuaValue::Number(n.as_f64().unwrap_or(0.0)),
        Value::String(s) => LuaValue::String(lua.create_string(s)?),
        Value::Array(items) => {
            let t = lua.create_table()?;
            for (i, item) in items.iter().enumerate() {
                t.raw_set(i + 1, to_lua(lua, item)?)?;
            }
            LuaValue::Table(t)
        }
        Value::Object(map) => {
            let t = lua.create_table()?;
            for (k, item) in map {
                t.raw_set(k.as_str(), to_lua(lua, item)?)?;
            }
            LuaValue::Table(t)
        }
    })
}
