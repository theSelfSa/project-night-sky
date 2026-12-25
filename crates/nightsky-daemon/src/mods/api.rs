//! The `nightsky` table a mod sees: what's always there, and what each granted
//! permission adds. A function of a permission the mod wasn't granted is
//! there anyway and says why it can't run, so a mod's mistake names the
//! permission rather than "attempt to call a nil value".
//!
//! Every function checks its arguments here, in the mod's call, so a mistake
//! fails with the mod's own line; nothing it sends can fail later in the app.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nightsky_engine::Action;
use nightsky_engine::mods::toml;
use mlua::{Function, LightUserData, Lua, Table, UserData, UserDataMethods, Value as LuaValue, VmState};
use serde_json::{Value, json};

use super::overlay::{self, Order, Place};
use super::store;
use super::{Check, EVENTS, Fire, Kind, ModState, OverlayState, Outlets, Timer, Wanted, media_json, window_json};
use crate::log;
use crate::script::{self, Owner, Pace};

/// Where a mod's handlers and its `nightsky` table are kept in its VM.
pub const HANDLERS: &str = "nightsky:handlers";
pub const NIGHTSKY: &str = "nightsky:table";
const MODULES: &str = "nightsky:modules";

const MOST_LABEL: usize = 80;
const MOST_TEXT: usize = 200;
const MOST_LOG: usize = 500;
/// Lines a second in `nightsky.log`.
const MOST_LOGS: u32 = 20;
/// Live timers, and the shortest each kind may be.
const MOST_TIMERS: usize = 16;
const SHORTEST_AFTER: u64 = 50;
const SHORTEST_EVERY: u64 = 250;
/// `nightsky.windows` calls that change a window, a second.
const MOST_WINDOW_CALLS: u32 = 30;
/// `nightsky.wait`, within a `command` only.
pub const MOST_WAIT_MS: u64 = 5_000;

/// What `nightsky.wait` yields first, so the host knows a wait from any other
/// yield: the address of this, which nothing in a mod can make.
static WAIT_MARK: u8 = 0;

pub fn wait_mark() -> LightUserData {
    LightUserData(std::ptr::addr_of!(WAIT_MARK) as *mut std::ffi::c_void)
}
/// Inside-layer recipes Glass has, by name.
pub const RECIPES: [&str; 4] = ["transparent-classic", "alpha-text", "dark-colours", "keep-backdrop"];
const BACKDROPS: [&str; 4] = ["acrylic", "mica", "tabbed", "none"];
const CORNERS: [&str; 3] = ["round", "small", "square"];

fn err(text: impl Into<String>) -> mlua::Error {
    mlua::Error::runtime(text.into())
}

fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

fn toml_to_lua(lua: &Lua, v: &toml::Value) -> mlua::Result<LuaValue> {
    Ok(match v {
        toml::Value::String(s) => LuaValue::String(lua.create_string(s)?),
        toml::Value::Integer(n) => LuaValue::Number(*n as f64),
        toml::Value::Float(n) => LuaValue::Number(*n),
        toml::Value::Boolean(b) => LuaValue::Boolean(*b),
        toml::Value::Datetime(d) => LuaValue::String(lua.create_string(d.to_string())?),
        toml::Value::Array(items) => {
            let t = lua.create_table()?;
            for item in items {
                t.push(toml_to_lua(lua, item)?)?;
            }
            t.set_readonly(true);
            LuaValue::Table(t)
        }
        toml::Value::Table(table) => LuaValue::Table(settings_table(lua, table)?),
    })
}

/// `nightsky.settings`: read-only all the way down.
pub fn settings_table(lua: &Lua, values: &toml::Table) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    for (k, v) in values {
        t.set(k.as_str(), toml_to_lua(lua, v)?)?;
    }
    t.set_readonly(true);
    Ok(t)
}

/// A function the mod wasn't granted: there, so a call says why it can't.
fn refused(lua: &Lua, what: &str, permission: &str) -> mlua::Result<Function> {
    let why = format!("nightsky.{what} needs the {permission} permission");
    lua.create_function(move |_, _: mlua::MultiValue| Err::<(), _>(err(why.clone())))
}

/// A table of refused functions, for a group the mod wasn't granted.
fn refused_table(lua: &Lua, prefix: &str, names: &[&str], permission: &str) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    for name in names {
        t.set(*name, refused(lua, &format!("{prefix}.{name}"), permission)?)?;
    }
    t.set_readonly(true);
    Ok(t)
}

/// Sends a message to the app, paced with everything else the mod sends.
type Send = Rc<dyn Fn(Value) -> mlua::Result<()>>;

/// One more of something limited to `most` a second, or an error.
fn per_second(cell: &std::cell::Cell<(Instant, u32)>, most: u32, what: &str) -> mlua::Result<()> {
    let now = Instant::now();
    let (since, n) = cell.get();
    let (since, n) = if now.saturating_duration_since(since) >= Duration::from_secs(1) { (now, 0) } else { (since, n) };
    if n >= most {
        return Err(err(format!("{what}: at most {most} a second")));
    }
    cell.set((since, n + 1));
    Ok(())
}

pub fn build(lua: &Lua, w: &Wanted, st: &Rc<ModState>, out: &Arc<Outlets>) -> mlua::Result<()> {
    let m = &w.manifest;
    lua.set_memory_limit((m.memory_mb.clamp(1, 64) as usize) << 20)?;
    let limit = st.clone();
    lua.set_interrupt(move |_| {
        if Instant::now() > limit.deadline.get() {
            return Err(err("took too long and was stopped"));
        }
        Ok(VmState::Continue)
    });
    lua.set_named_registry_value(HANDLERS, lua.create_table()?)?;
    lua.set_named_registry_value(MODULES, lua.create_table()?)?;
    let has = |p: &str| w.has(p) && m.permissions.iter().any(|q| q == p);

    let nightsky = lua.create_table()?;
    let granted = w.granted.clone();
    nightsky.set(
        "on",
        lua.create_function(move |lua, (event, handler): (String, Option<Function>)| {
            let Some((_, needs)) = Kind::of(&event) else {
                let all: Vec<&str> = EVENTS.iter().map(|(_, n, _)| *n).collect();
                return Err(err(format!("nightsky.on: no event \"{event}\" ({})", all.join(", "))));
            };
            if let Some(needs) = needs
                && !granted.iter().any(|g| g == needs)
            {
                return Err(err(format!("nightsky.on: {event} needs the {needs} permission")));
            }
            lua.named_registry_value::<Table>(HANDLERS)?.set(event, handler)
        })?,
    )?;
    nightsky.set("settings", settings_table(lua, &w.settings)?)?;
    let info = lua.create_table()?;
    info.set("id", m.id.as_str())?;
    info.set("name", m.name.as_str())?;
    info.set("version", m.version.as_str())?;
    info.set("folder_name", m.id.as_str())?;
    info.set_readonly(true);
    nightsky.set("mod", info)?;
    let version = lua.create_table()?;
    version.set("nightsky", env!("CARGO_PKG_VERSION"))?;
    version.set("api", nightsky_engine::mods::API)?;
    version.set_readonly(true);
    nightsky.set("version", version)?;
    let start = Instant::now();
    nightsky.set("time", lua.create_function(move |_, ()| Ok(start.elapsed().as_secs_f64() * 1000.0))?)?;

    // Everything a mod sends counts towards one pace, as a script's does.
    let pace = RefCell::new(Pace::new(Instant::now()));
    let allow: Rc<dyn Fn() -> mlua::Result<()>> = Rc::new(move || {
        if !pace.borrow_mut().allows(Instant::now()) {
            return Err(err("sent too much in a second and was stopped"));
        }
        Ok(())
    });
    let (paced, poster, id) = (allow.clone(), out.clone(), m.id.clone());
    let send: Send = Rc::new(move |message: Value| {
        paced()?;
        (poster.post)(&id, message);
        Ok(())
    });
    let (logged, id, logs) = (allow, m.id.clone(), std::cell::Cell::new((Instant::now(), 0)));
    nightsky.set(
        "log",
        lua.create_function(move |_, text: LuaValue| {
            per_second(&logs, MOST_LOGS, "nightsky.log")?;
            logged()?;
            let text = match text {
                LuaValue::String(s) => s.to_string_lossy(),
                other => format!("{other:?}"),
            };
            log::info(format!("mod {id}: {}", cut(&text, MOST_LOG)));
            Ok(())
        })?,
    )?;
    timers(lua, &nightsky, st)?;
    nightsky.set("store", store_table(lua, st)?)?;
    nightsky.set("wait", wait(lua, st)?)?;
    require(lua, w)?;

    island(lua, &nightsky, has("island"), &m.name, &m.id, &send)?;
    windows(lua, &nightsky, has("windows.read"), has("windows.control"), st, out, &send)?;
    actions(lua, &nightsky, has("actions"), has("programs"), has("input.send"), &m.id, &send)?;
    if has("media") {
        let reads = out.clone();
        nightsky.set("media", lua.create_function(move |lua, ()| store::to_lua(lua, &media_json((reads.reads.media)().as_ref())))?)?;
    } else {
        nightsky.set("media", refused(lua, "media", "media")?)?;
    }
    overlays(lua, &nightsky, has("overlay"), st, out)?;
    glass(lua, &nightsky, has("glass"), st, &send)?;

    nightsky.set_readonly(true);
    lua.set_named_registry_value(NIGHTSKY, nightsky.clone())?;
    lua.globals().set("nightsky", nightsky)?;
    lua.sandbox(true)?;
    // The sandbox marks the globals "safe", which lets Luau resolve `nightsky.settings.style`
    // once, at load, and keep that value. Settings change under a running mod, so
    // every lookup goes to the table. (The libraries stay read-only either way.)
    lua.globals().set_safeenv(false);
    Ok(())
}

/// `nightsky.wait(ms)`: the command's coroutine yields to the host, which
/// resumes it from the mod's timers when the time is up, so nothing else
/// waits meanwhile. Only in a command's own flow (not in a coroutine of the
/// mod's own), at most 5 s a call and never past the command's deadline; a
/// wait counts as one of the mod's timers.
fn wait(lua: &Lua, st: &Rc<ModState>) -> mlua::Result<Function> {
    let waiting = st.clone();
    let check = lua.create_function(move |lua, ms: f64| {
        let here = lua.current_thread().to_pointer();
        if !waiting.command.borrow().as_ref().is_some_and(|t| t.to_pointer() == here) {
            return Err(err("nightsky.wait: only in a command, not in a coroutine of its own; use nightsky.after elsewhere"));
        }
        if !ms.is_finite() || ms < 0.0 {
            return Err(err("nightsky.wait: a number of milliseconds"));
        }
        if waiting.timers.borrow().len() >= MOST_TIMERS {
            return Err(err(format!("nightsky.wait: at most {MOST_TIMERS} timers and waits at once")));
        }
        let left = waiting.deadline.get().saturating_duration_since(Instant::now());
        Ok(Duration::from_millis(ms.min(MOST_WAIT_MS as f64) as u64).min(left).as_millis() as f64)
    })?;
    let yield_: Function = lua.globals().get::<Table>("coroutine")?.get("yield")?;
    lua.load("local check, yield, mark = ...\nreturn function(ms)\n\tyield(mark, check(ms))\nend")
        .set_name("=nightsky.wait")
        .call((check, yield_, LuaValue::LightUserData(wait_mark())))
}

/// `nightsky.after(ms, fn)` and `nightsky.every(ms, fn)`, each giving a handle with `:cancel()`.
fn timers(lua: &Lua, nightsky: &Table, st: &Rc<ModState>) -> mlua::Result<()> {
    for (name, repeat, shortest) in [("after", false, SHORTEST_AFTER), ("every", true, SHORTEST_EVERY)] {
        let st = st.clone();
        nightsky.set(
            name,
            lua.create_function(move |lua, (ms, f): (f64, Function)| {
                if !ms.is_finite() || ms < shortest as f64 {
                    return Err(err(format!("nightsky.{name}: at least {shortest} ms")));
                }
                let mut timers = st.timers.borrow_mut();
                if timers.len() >= MOST_TIMERS {
                    return Err(err(format!("nightsky.{name}: at most {MOST_TIMERS} timers at once")));
                }
                let id = st.next_timer.get();
                st.next_timer.set(id + 1);
                let every = Duration::from_millis(ms.min(86_400_000.0) as u64);
                timers.push(Timer { id, due: Instant::now() + every, every: repeat.then_some(every), fire: Fire::Call(f) });
                drop(timers);
                let handle = lua.create_table()?;
                let owner = st.clone();
                handle.set(
                    "cancel",
                    lua.create_function(move |_, _: mlua::MultiValue| {
                        owner.timers.borrow_mut().retain(|t| t.id != id);
                        Ok(())
                    })?,
                )?;
                handle.set_readonly(true);
                Ok(handle)
            })?,
        )?;
    }
    Ok(())
}

fn store_table(lua: &Lua, st: &Rc<ModState>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let key_of = |key: &str| -> mlua::Result<()> {
        if key.is_empty() || key.chars().count() > 200 {
            return Err(err("nightsky.store: a key is 1 to 200 characters"));
        }
        Ok(())
    };
    let reads = st.clone();
    t.set(
        "get",
        lua.create_function(move |lua, key: String| {
            key_of(&key)?;
            match reads.store.borrow().get(&key) {
                Some(v) => store::to_lua(lua, v),
                None => Ok(LuaValue::Nil),
            }
        })?,
    )?;
    let writes = st.clone();
    t.set(
        "set",
        lua.create_function(move |_, (key, value): (String, LuaValue)| {
            key_of(&key)?;
            let value = match value {
                LuaValue::Nil => None,
                v => Some(store::to_json(&v, 0).map_err(|e| err(format!("nightsky.store.set: {e}")))?),
            };
            writes.store.borrow_mut().set(&key, value, Instant::now()).map_err(|e| err(format!("nightsky.store.set: {e}")))
        })?,
    )?;
    let lists = st.clone();
    t.set("keys", lua.create_function(move |_, ()| Ok(lists.store.borrow().keys()))?)?;
    t.set_readonly(true);
    Ok(t)
}

/// `require("lib/util")`: another `.luau` file in the mod's own folder, run
/// once, its result kept. Nothing outside the folder can be named.
fn require(lua: &Lua, w: &Wanted) -> mlua::Result<()> {
    let files = Rc::new(w.files.clone());
    let id = w.manifest.id.clone();
    let f = lua.create_function(move |lua, name: String| {
        let trimmed = name.trim_start_matches("./");
        let path = if trimmed.to_ascii_lowercase().ends_with(".luau") { trimmed.to_string() } else { format!("{trimmed}.luau") };
        let path = nightsky_engine::mods::inner_path(&path).map_err(|e| err(format!("require \"{name}\": {e}")))?;
        let modules: Table = lua.named_registry_value(MODULES)?;
        match modules.get::<LuaValue>(path.as_str())? {
            LuaValue::Nil => {}
            LuaValue::LightUserData(_) => return Err(err(format!("require \"{name}\": it requires itself, through another file"))),
            done => return Ok(done),
        }
        let Some((_, source)) = files.iter().find(|(p, _)| p.eq_ignore_ascii_case(&path)) else {
            return Err(err(format!("require \"{name}\": no {path} in the mod's folder")));
        };
        modules.set(path.as_str(), LuaValue::LightUserData(mlua::LightUserData(std::ptr::null_mut())))?;
        let result = lua.load(source.as_str()).set_name(format!("={id}/{path}")).call::<LuaValue>(());
        let value = match result {
            Ok(LuaValue::Nil) => LuaValue::Boolean(true),
            Ok(v) => v,
            Err(e) => {
                modules.set(path.as_str(), LuaValue::Nil)?;
                return Err(e);
            }
        };
        modules.set(path.as_str(), value.clone())?;
        Ok(value)
    })?;
    lua.globals().set("require", f)
}

fn island(lua: &Lua, nightsky: &Table, granted: bool, name: &str, id: &str, send: &Send) -> mlua::Result<()> {
    if !granted {
        nightsky.set("notify", refused(lua, "notify", "island")?)?;
        nightsky.set("chip", refused(lua, "chip", "island")?)?;
        nightsky.set("activity", refused_table(lua, "activity", &["start", "update", "finish", "end", "remove"], "island")?)?;
        return Ok(());
    }
    // What a mod shows says it's the mod's: its name first.
    let (notify, from) = (send.clone(), name.to_string());
    nightsky.set(
        "notify",
        lua.create_function(move |_, (title, text): (String, Option<String>)| {
            let title = if title.trim().is_empty() { from.clone() } else { format!("{from} · {}", title.trim()) };
            notify(json!({ "op": "notify", "title": cut(&title, MOST_TEXT), "text": cut(&text.unwrap_or_default(), MOST_TEXT) }))
        })?,
    )?;
    let (chip, from) = (send.clone(), name.to_string());
    nightsky.set(
        "chip",
        lua.create_function(move |_, (label, options): (String, Option<Table>)| {
            if label.trim().is_empty() {
                return Err(err("nightsky.chip: the label is empty"));
            }
            let icon: Option<String> = options.as_ref().map(|o| o.get("icon")).transpose()?.flatten();
            let tone: Option<String> = options.as_ref().map(|o| o.get("tone")).transpose()?.flatten();
            let tone = tone.unwrap_or_else(|| "plain".into());
            if !["plain", "good", "warn", "alert"].contains(&tone.as_str()) {
                return Err(err(format!("nightsky.chip: no tone \"{tone}\" (plain, good, warn, alert)")));
            }
            chip(json!({ "op": "chip", "label": cut(&format!("{from} · {}", label.trim()), MOST_LABEL), "icon": cut(&icon.unwrap_or_else(|| "info".into()), 40), "tone": tone }))
        })?,
    )?;
    let t = lua.create_table()?;
    for (key, what) in [("start", "start"), ("update", "set"), ("finish", "end"), ("end", "end"), ("remove", "remove")] {
        let (send, id) = (send.clone(), id.to_string());
        t.set(key, lua.create_function(move |_, (act, fields): (String, Option<Table>)| send(script::activity_message(Owner::Mod(&id), &act, what, fields.as_ref())?))?)?;
    }
    t.set_readonly(true);
    nightsky.set("activity", t)
}

const CONTROLS: [&str; 8] = ["minimize", "restore", "maximize", "close", "activate", "move", "topmost", "to_desktop"];

fn windows(lua: &Lua, nightsky: &Table, read: bool, control: bool, st: &Rc<ModState>, out: &Arc<Outlets>, send: &Send) -> mlua::Result<()> {
    let t = lua.create_table()?;
    if read {
        let reads = out.clone();
        nightsky.set("focus", lua.create_function(move |lua, ()| store::to_lua(lua, &super::Event::Focus((reads.reads.focus)()).payload()))?)?;
        let reads = out.clone();
        t.set(
            "list",
            lua.create_function(move |lua, ()| {
                let list: Vec<Value> = (reads.reads.windows)().iter().map(window_json).collect();
                store::to_lua(lua, &Value::Array(list))
            })?,
        )?;
    } else {
        nightsky.set("focus", refused(lua, "focus", "windows.read")?)?;
        t.set("list", refused(lua, "windows.list", "windows.read")?)?;
    }
    for name in CONTROLS {
        if !control {
            t.set(name, refused(lua, &format!("windows.{name}"), "windows.control")?)?;
            continue;
        }
        let (st, reads, send) = (st.clone(), out.clone(), send.clone());
        t.set(
            name,
            lua.create_function(move |_, (id, arg): (f64, LuaValue)| -> mlua::Result<(bool, Option<String>)> {
                let what = format!("nightsky.windows.{name}");
                if !id.is_finite() || id.fract() != 0.0 {
                    return Err(err(format!("{what}: a window id is a whole number")));
                }
                let id = id as isize;
                let mut message = json!({ "op": "mod_window", "do": name, "id": id });
                match name {
                    "move" => {
                        let LuaValue::Table(r) = &arg else { return Err(err(format!("{what}: needs {{ x, y, w, h }}"))) };
                        for key in ["x", "y", "w", "h"] {
                            let v: Option<f64> = r.get(key)?;
                            let Some(v) = v.filter(|v| v.is_finite()) else { return Err(err(format!("{what}: {key} is a number"))) };
                            let (low, high) = if key == "w" || key == "h" { (1.0, 16384.0) } else { (-32768.0, 32767.0) };
                            if !(low..=high).contains(&v) {
                                return Err(err(format!("{what}: {key} is {low} to {high}")));
                            }
                            message[key] = json!(v.round() as i32);
                        }
                    }
                    "topmost" => {
                        let LuaValue::Boolean(on) = arg else { return Err(err(format!("{what}: needs true or false"))) };
                        message["on"] = json!(on);
                    }
                    "to_desktop" => {
                        let index = match arg {
                            LuaValue::Integer(n) => n as f64,
                            LuaValue::Number(n) => n,
                            _ => return Err(err(format!("{what}: needs a desktop number, from 1"))),
                        };
                        if !(1.0..=20.0).contains(&index) || index.fract() != 0.0 {
                            return Err(err(format!("{what}: a desktop number is 1 to 20")));
                        }
                        message["index"] = json!(index as u32);
                    }
                    _ => {}
                }
                per_second(&st.windows_pace, MOST_WINDOW_CALLS, &what)?;
                match (reads.reads.check)(id) {
                    Check::Gone => return Ok((false, Some("no such window".into()))),
                    Check::Ours => return Ok((false, Some("one of Project Night Sky's own windows".into()))),
                    Check::Admin if !matches!(name, "activate" | "close") => return Ok((false, Some("admin window".into()))),
                    _ => {}
                }
                send(message)?;
                Ok((true, None))
            })?,
        )?;
    }
    t.set_readonly(true);
    nightsky.set("windows", t)
}

#[allow(clippy::too_many_arguments)]
fn actions(lua: &Lua, nightsky: &Table, actions: bool, programs: bool, input: bool, own: &str, send: &Send) -> mlua::Result<()> {
    let granted = move |p: &str| match p {
        "actions" => actions,
        "programs" => programs,
        "input.send" => input,
        _ => false,
    };
    let (run_send, own_id) = (send.clone(), own.to_string());
    let run = lua.create_function(move |_, action: String| {
        let needs = nightsky_engine::mods::action_needs(&action, &own_id).map_err(|e| err(format!("nightsky.run: {e}")))?;
        if !granted(needs) {
            return Err(err(format!("nightsky.run: \"{}\" needs the {needs} permission", cut(&action, 60))));
        }
        Action::parse(&action).map_err(|e| err(format!("nightsky.run: {e}")))?;
        run_send(json!({ "op": "run", "action": action }))
    })?;
    nightsky.set("run", run.clone())?;
    if input {
        let keys = run.clone();
        nightsky.set("keys", lua.create_function(move |_, combo: String| keys.call::<()>(format!("keys:{combo}")))?)?;
        nightsky.set("text", lua.create_function(move |_, s: String| run.call::<()>(format!("text:{s}")))?)?;
    } else {
        nightsky.set("keys", refused(lua, "keys", "input.send")?)?;
        nightsky.set("text", refused(lua, "text", "input.send")?)?;
    }
    Ok(())
}

/// An overlay, as the mod holds it.
struct OverlayHandle {
    st: Rc<ModState>,
    out: Arc<Outlets>,
    n: u32,
}

impl OverlayHandle {
    fn key(&self) -> overlay::Key {
        (self.st.id.clone(), self.n)
    }

    fn with<R>(&self, f: impl FnOnce(&mut OverlayState) -> mlua::Result<R>) -> mlua::Result<R> {
        let mut all = self.st.overlays.borrow_mut();
        let o = all.iter_mut().find(|o| o.n == self.n).ok_or_else(|| err("nightsky.overlay: this overlay was closed"))?;
        f(o)
    }

    fn add(&self, kind: &'static str, t: &Table) -> mlua::Result<()> {
        let prim = overlay::shape(kind, t)?;
        self.with(|o| {
            if o.shapes.len() >= overlay::MOST_SHAPES {
                return Err(err(format!("nightsky.overlay: at most {} shapes before present", overlay::MOST_SHAPES)));
            }
            o.shapes.push(prim);
            Ok(())
        })
    }
}

impl UserData for OverlayHandle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("clear", |_, this, ()| {
            this.with(|o| {
                o.shapes.clear();
                o.regions.clear();
                Ok(())
            })
        });
        for kind in ["rect", "line", "text", "icon", "ring"] {
            methods.add_method(kind, move |_, this, t: Table| this.add(kind, &t));
        }
        methods.add_method("region", |_, this, t: Table| {
            let region = overlay::region(&t)?;
            this.with(|o| {
                if !o.spec.clickable {
                    return Err(err("nightsky.overlay: a region needs clickable = true on new"));
                }
                if o.regions.len() >= overlay::MOST_REGIONS {
                    return Err(err(format!("nightsky.overlay: at most {} regions", overlay::MOST_REGIONS)));
                }
                o.regions.push(region);
                Ok(())
            })
        });
        methods.add_method("present", |_, this, ()| {
            let (shapes, regions) = this.with(|o| {
                let now = Instant::now();
                let (since, n) = o.presents;
                let (since, n) = if now.saturating_duration_since(since) >= Duration::from_secs(1) { (now, 0) } else { (since, n) };
                if n >= overlay::MOST_PRESENTS {
                    return Err(err(format!("nightsky.overlay: at most {} presents a second", overlay::MOST_PRESENTS)));
                }
                o.presents = (since, n + 1);
                Ok((o.shapes.clone(), o.regions.clone()))
            })?;
            (this.out.draw)(Order::Present { key: this.key(), shapes, regions });
            Ok(())
        });
        methods.add_method("show", |_, this, on: bool| {
            this.with(|_| Ok(()))?;
            (this.out.draw)(Order::Show { key: this.key(), on });
            Ok(())
        });
        methods.add_method("opacity", |_, this, opacity: f64| {
            if !(0.0..=1.0).contains(&opacity) {
                return Err(err("nightsky.overlay: opacity is 0 to 1"));
            }
            this.with(|_| Ok(()))?;
            (this.out.draw)(Order::Opacity { key: this.key(), opacity: opacity as f32 });
            Ok(())
        });
        methods.add_method("move", |_, this, t: Table| {
            let spec = overlay::spec(&t)?;
            check_place(&this.out, &spec.place)?;
            this.with(|o| {
                if spec.clickable != o.spec.clickable {
                    return Err(err("nightsky.overlay: clickable is set on new"));
                }
                o.spec = spec.clone();
                Ok(())
            })?;
            (this.out.draw)(Order::Move { key: this.key(), spec });
            Ok(())
        });
        methods.add_method("close", |_, this, ()| {
            let had = {
                let mut all = this.st.overlays.borrow_mut();
                let before = all.len();
                all.retain(|o| o.n != this.n);
                all.len() != before
            };
            if had {
                (this.out.draw)(Order::Close { key: this.key() });
            }
            Ok(())
        });
        methods.add_method("size", |_, this, ()| {
            let spec = this.with(|o| Ok(o.spec.clone()))?;
            Ok(match spec.place {
                Place::Window { id, inset } => match (this.out.reads.frame)(id) {
                    Some((_, _, w, h)) => (((w as f32) - 2.0 * inset).max(0.0), ((h as f32) - 2.0 * inset).max(0.0)),
                    None => (0.0, 0.0),
                },
                _ => (spec.w, spec.h),
            })
        });
    }
}

fn check_place(out: &Outlets, place: &Place) -> mlua::Result<()> {
    if let Place::Window { id, .. } = place {
        match (out.reads.check)(*id) {
            Check::Gone => return Err(err("nightsky.overlay: no such window")),
            Check::Ours => return Err(err("nightsky.overlay: not over Project Night Sky's own windows")),
            _ => {}
        }
    }
    Ok(())
}

fn overlays(lua: &Lua, nightsky: &Table, granted: bool, st: &Rc<ModState>, out: &Arc<Outlets>) -> mlua::Result<()> {
    if !granted {
        return nightsky.set("overlay", refused_table(lua, "overlay", &["new"], "overlay")?);
    }
    let t = lua.create_table()?;
    let (st, out) = (st.clone(), out.clone());
    t.set(
        "new",
        lua.create_function(move |_, spec: Table| {
            let spec = overlay::spec(&spec)?;
            check_place(&out, &spec.place)?;
            if st.overlays.borrow().len() >= overlay::MOST_OVERLAYS {
                return Err(err(format!("nightsky.overlay: at most {} overlays at once", overlay::MOST_OVERLAYS)));
            }
            let n = st.next_overlay.get();
            st.next_overlay.set(n + 1);
            st.overlays.borrow_mut().push(OverlayState { n, spec: spec.clone(), shapes: Vec::new(), regions: Vec::new(), presents: (Instant::now(), 0) });
            (out.draw)(Order::Open { key: (st.id.clone(), n), spec });
            Ok(OverlayHandle { st: st.clone(), out: out.clone(), n })
        })?,
    )?;
    t.set_readonly(true);
    nightsky.set("overlay", t)
}

/// The app, if it's in one of the mod's own app lists.
fn listed(st: &ModState, app: &str, what: &str) -> mlua::Result<String> {
    let app = app.trim().to_ascii_lowercase();
    if app.is_empty() || app.contains(['/', '\\']) {
        return Err(err(format!("nightsky.glass.{what}: an app is its file name, like notepad.exe")));
    }
    let listed = nightsky_engine::mods::listed_apps(&st.manifest, &st.settings.borrow());
    if !listed.iter().any(|a| a.eq_ignore_ascii_case(&app)) {
        return Err(err(format!("nightsky.glass.{what}: {app} isn't in one of this mod's app lists, so the user didn't pick it")));
    }
    Ok(app)
}

fn glass(lua: &Lua, nightsky: &Table, granted: bool, st: &Rc<ModState>, send: &Send) -> mlua::Result<()> {
    if !granted {
        return nightsky.set("glass", refused_table(lua, "glass", &["backdrop", "recipe", "clear"], "glass")?);
    }
    let t = lua.create_table()?;
    let (s, sent) = (st.clone(), send.clone());
    t.set(
        "backdrop",
        lua.create_function(move |_, (app, options): (String, Option<Table>)| -> mlua::Result<(bool, Option<String>)> {
            let app = listed(&s, &app, "backdrop")?;
            let mut rule = serde_json::Map::new();
            if let Some(o) = &options {
                for pair in o.pairs::<String, LuaValue>() {
                    let (key, value) = pair?;
                    let text = |v: &LuaValue| -> mlua::Result<String> {
                        match v {
                            LuaValue::String(s) => Ok(s.to_string_lossy().to_ascii_lowercase()),
                            _ => Err(err(format!("nightsky.glass.backdrop: {key} is text"))),
                        }
                    };
                    let colour = |v: &str| v.len() == 7 && v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_hexdigit());
                    match key.as_str() {
                        "kind" => match text(&value)? {
                            k if BACKDROPS.contains(&k.as_str()) => drop(rule.insert("backdrop".into(), json!(k))),
                            k => return Err(err(format!("nightsky.glass.backdrop: no kind \"{k}\" ({})", BACKDROPS.join(", ")))),
                        },
                        "dark_title" => match value {
                            LuaValue::Boolean(b) => drop(rule.insert("dark".into(), json!(if b { "on" } else { "off" }))),
                            _ => return Err(err("nightsky.glass.backdrop: dark_title is true or false")),
                        },
                        "corners" => match text(&value)? {
                            c if CORNERS.contains(&c.as_str()) => drop(rule.insert("corners".into(), json!(c))),
                            c => return Err(err(format!("nightsky.glass.backdrop: no corners \"{c}\" ({})", CORNERS.join(", ")))),
                        },
                        "border" => match text(&value)? {
                            b if b == "none" || colour(&b) => drop(rule.insert("border".into(), json!(b))),
                            _ => return Err(err("nightsky.glass.backdrop: border is #rrggbb or none")),
                        },
                        "title" => match text(&value)? {
                            c if colour(&c) => drop(rule.insert("title".into(), json!(c))),
                            _ => return Err(err("nightsky.glass.backdrop: title is #rrggbb")),
                        },
                        "extend" => match value {
                            LuaValue::Boolean(b) => drop(rule.insert("extend".into(), json!(b))),
                            _ => return Err(err("nightsky.glass.backdrop: extend is true or false")),
                        },
                        other => return Err(err(format!("nightsky.glass.backdrop: no option \"{other}\" (kind, dark_title, corners, border, title, extend)"))),
                    }
                }
            }
            if !s.context.borrow().glass_on {
                return Ok((false, Some("Glass is off in Settings".into())));
            }
            s.glass.borrow_mut().insert(app.clone());
            sent(json!({ "op": "mod_glass", "do": "backdrop", "app": app, "rule": Value::Object(rule) }))?;
            Ok((true, None))
        })?,
    )?;
    let (s, sent) = (st.clone(), send.clone());
    t.set(
        "recipe",
        lua.create_function(move |_, (app, recipe): (String, String)| -> mlua::Result<(bool, Option<String>)> {
            let app = listed(&s, &app, "recipe")?;
            if !RECIPES.contains(&recipe.as_str()) {
                return Err(err(format!("nightsky.glass.recipe: no recipe \"{recipe}\" ({})", RECIPES.join(", "))));
            }
            let context = s.context.borrow();
            if !context.glass_on {
                return Ok((false, Some("Glass is off in Settings".into())));
            }
            if !context.glass_inside.iter().any(|a| a.eq_ignore_ascii_case(&app)) {
                return Ok((false, Some(format!("the inside layer is off for {app} in Settings › Windows › Glass"))));
            }
            drop(context);
            s.glass.borrow_mut().insert(app.clone());
            sent(json!({ "op": "mod_glass", "do": "recipe", "app": app, "recipe": recipe }))?;
            Ok((true, None))
        })?,
    )?;
    let (s, sent) = (st.clone(), send.clone());
    t.set(
        "clear",
        lua.create_function(move |_, app: String| {
            let app = listed(&s, &app, "clear")?;
            if s.glass.borrow_mut().remove(&app) {
                sent(json!({ "op": "mod_glass", "do": "clear", "app": app }))?;
            }
            Ok(())
        })?,
    )?;
    t.set_readonly(true);
    nightsky.set("glass", t)
}
