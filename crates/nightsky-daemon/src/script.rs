//! Luau scripts: `script:<name>` runs `%APPDATA%\Project Night Sky\scripts\<name>.luau`.
//!
//! A script returns a function; Project Night Sky calls it each time the key or knob
//! fires, with `nil` for a key, `-1`/`+1` for a knob turn, or the text after
//! the name (`script:name:text`). The file loads once (its locals keep state
//! between calls) and again when it changes. Scripts run on their own thread,
//! sandboxed, with a time limit; what they do goes back to the app as actions.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use nightsky_engine::Action;
use mlua::{Function, Lua, MultiValue, Value as LuaValue, VmState};
use serde_json::{Value, json};

use crate::{log, paths};

/// Written to the scripts folder on first run.
pub const EXAMPLES: [(&str, &str); 3] = [
    ("date.luau", include_str!("../../../examples/scripts/date.luau")),
    ("stepper.luau", include_str!("../../../examples/scripts/stepper.luau")),
    ("progress.luau", include_str!("../../../examples/scripts/progress.luau")),
];

/// The longest one call may take, waits included.
const LIMIT: Duration = Duration::from_secs(10);
const MAX_WAIT_MS: u64 = 5000;
/// The most memory one script's Luau may hold.
const MOST_MEMORY: usize = 32 << 20;
/// The most a script may post in a second, which go on a queue with no end. A
/// knob spun fast is about 60 notches, so a script that keeps up has room.
const MOST_POSTS_A_SECOND: u32 = 120;

/// What the focused window is, for `nightsky.focus()`; set by the app.
pub static FOCUS: Mutex<(String, String, String)> = Mutex::new((String::new(), String::new(), String::new()));

type Post = Box<dyn Fn(Value) + Send>;

/// Starts its thread the first time a script runs, so Project Night Sky without
/// scripts carries no script engine at all.
pub struct Scripts {
    post: Option<Post>,
    jobs: Option<Sender<String>>,
}

impl Scripts {
    /// `post` hands a message (`run` or `notify`, as on the local channel) to the app.
    pub fn new(post: impl Fn(Value) + Send + 'static) -> Self {
        Self { post: Some(Box::new(post)), jobs: None }
    }

    pub fn run(&mut self, arg: &str) -> bool {
        if self.jobs.is_none() {
            let (tx, rx) = channel();
            // Gone only if starting the thread failed before: scripts stay off.
            let Some(post) = self.post.take() else { return false };
            if std::thread::Builder::new().name("nightsky-scripts".into()).spawn(move || worker(rx, post)).is_err() {
                return false;
            }
            self.jobs = Some(tx);
        }
        self.jobs.as_ref().is_some_and(|jobs| jobs.send(arg.to_string()).is_ok())
    }
}

pub fn folder() -> PathBuf {
    paths::config_dir().join("scripts")
}

struct Loaded {
    modified: SystemTime,
    deadline: Rc<Cell<Instant>>,
    function: Function,
    _lua: Lua,
}

/// Counts what a script (or a mod) posts in the current second.
pub(crate) struct Pace {
    since: Instant,
    posted: u32,
}

impl Pace {
    pub(crate) fn new(now: Instant) -> Self {
        Self { since: now, posted: 0 }
    }

    pub(crate) fn allows(&mut self, now: Instant) -> bool {
        if now.saturating_duration_since(self.since) >= Duration::from_secs(1) {
            self.since = now;
            self.posted = 0;
        }
        self.posted += 1;
        self.posted <= MOST_POSTS_A_SECOND
    }
}

fn worker(jobs: Receiver<String>, post: Post) {
    let post = Rc::new(post);
    let mut loaded: HashMap<String, Loaded> = HashMap::new();
    for job in jobs {
        let (name, input) = job.split_once(':').map_or((job.as_str(), None), |(n, i)| (n, Some(i)));
        if let Err(e) = call(&mut loaded, &post, name, input) {
            let first = e.lines().next().unwrap_or_default().to_string();
            log::warn(format!("script {name}: {e}"));
            post(json!({ "op": "notify", "title": format!("Script {name}"), "text": first }));
        }
    }
}

fn call(loaded: &mut HashMap<String, Loaded>, post: &Rc<Post>, name: &str, input: Option<&str>) -> Result<(), String> {
    if name.is_empty() || name.contains(['/', '\\', '.']) {
        return Err("a script name is a plain file name, without folders or .luau".into());
    }
    let file = folder().join(format!("{name}.luau"));
    let modified = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .map_err(|_| format!("no script at {}", file.display()))?;
    if loaded.get(name).is_none_or(|l| l.modified != modified) {
        let source = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        let script = load(name, &source, post.clone()).map_err(|e| e.to_string())?;
        loaded.insert(name.to_string(), Loaded { modified, ..script });
    }
    let script = &loaded[name];
    script.deadline.set(Instant::now() + LIMIT);
    let input = match input {
        None => LuaValue::Nil,
        Some(text) => match text.trim_start_matches('+').parse::<f64>() {
            Ok(n) => LuaValue::Number(n),
            Err(_) => LuaValue::String(script._lua.create_string(text).map_err(|e| e.to_string())?),
        },
    };
    script.function.call::<MultiValue>(input).map(|_| ()).map_err(|e| e.to_string())
}

/// A fresh sandboxed VM with the `nightsky` table; runs the file once and keeps
/// the function it returns.
fn load(name: &str, source: &str, post: Rc<Post>) -> mlua::Result<Loaded> {
    let lua = Lua::new();
    lua.set_memory_limit(MOST_MEMORY)?;
    let deadline = Rc::new(Cell::new(Instant::now() + LIMIT));
    let limit = deadline.clone();
    lua.set_interrupt(move |_| {
        if Instant::now() > limit.get() {
            return Err(mlua::Error::runtime("took longer than 10 s and was stopped"));
        }
        Ok(VmState::Continue)
    });

    let nightsky = lua.create_table()?;
    let pace = RefCell::new(Pace { since: Instant::now(), posted: 0 });
    let paced = Rc::new(move |message: Value| {
        if !pace.borrow_mut().allows(Instant::now()) {
            return Err(mlua::Error::runtime("sent too much in a second and was stopped"));
        }
        post(message);
        Ok(())
    });
    let send = paced.clone();
    // Runs any action, checked here so a typo fails in the script, not later.
    let run = lua.create_function(move |_, action: String| {
        Action::parse(&action).map_err(mlua::Error::runtime)?;
        send(json!({ "op": "run", "action": action }))
    })?;
    nightsky.set("run", run.clone())?;
    let keys = run.clone();
    nightsky.set("keys", lua.create_function(move |_, combo: String| keys.call::<()>(format!("keys:{combo}")))?)?;
    let text = run.clone();
    nightsky.set("text", lua.create_function(move |_, s: String| text.call::<()>(format!("text:{s}")))?)?;
    nightsky.set("activity", activity_table(&lua, name, paced.clone())?)?;
    let send = paced;
    nightsky.set(
        "notify",
        lua.create_function(move |_, (title, text): (String, Option<String>)| send(json!({ "op": "notify", "title": title, "text": text.unwrap_or_default() })))?,
    )?;
    nightsky.set(
        "wait",
        lua.create_function(|_, ms: u64| {
            std::thread::sleep(Duration::from_millis(ms.min(MAX_WAIT_MS)));
            Ok(())
        })?,
    )?;
    nightsky.set(
        "focus",
        lua.create_function(|lua, ()| {
            let (exe, title, url) = FOCUS.lock().unwrap_or_else(|p| p.into_inner()).clone();
            let t = lua.create_table()?;
            t.set("exe", exe)?;
            t.set("title", title)?;
            t.set("url", url)?;
            Ok(t)
        })?,
    )?;
    let start = Instant::now();
    nightsky.set("time", lua.create_function(move |_, ()| Ok(start.elapsed().as_secs_f64() * 1000.0))?)?;
    let script = name.to_string();
    nightsky.set("log", lua.create_function(move |_, s: String| {
        log::info(format!("script {script}: {s}"));
        Ok(())
    })?)?;
    lua.globals().set("nightsky", nightsky)?;
    lua.sandbox(true)?;

    let function = match lua.load(source).set_name(format!("={name}.luau")).eval::<LuaValue>()? {
        LuaValue::Function(f) => f,
        _ => return Err(mlua::Error::runtime("the script must end with `return function(input) ... end`")),
    };
    Ok(Loaded { modified: SystemTime::UNIX_EPOCH, deadline, function, _lua: lua })
}

/// The longest id a script may give an activity, and the longest text in one.
const MOST_ID: usize = 64;
const MOST_TEXT: usize = 200;
/// What `start` and `update` may say, as the channel's `activity` op has it.
const ACTIVITY_TEXT: [&str; 6] = ["title", "detail", "value", "icon", "app", "kind"];
const ACTIVITY_NUMBERS: [&str; 5] = ["progress", "percent", "seconds_left", "seconds_in", "stale_seconds"];
const KINDS: [&str; 6] = ["progress", "call", "countdown", "recording", "session", "state"];
const PHASES: [&str; 3] = ["running", "paused", "needs_you"];

type Paced = Rc<dyn Fn(Value) -> mlua::Result<()>>;

/// `nightsky.activity`: `start`, `update`, `finish` (also `["end"]`, as `end` is
/// a word of Luau's own) and `remove`, each one `activity` message on the
/// channel, paced with everything else the script sends.
fn activity_table(lua: &Lua, script: &str, send: Paced) -> mlua::Result<mlua::Table> {
    let t = lua.create_table()?;
    for (key, what) in [("start", "start"), ("update", "set"), ("finish", "end"), ("end", "end"), ("remove", "remove")] {
        let (send, script) = (send.clone(), script.to_string());
        t.set(key, lua.create_function(move |_, (id, fields): (String, Option<mlua::Table>)| send(activity_message(Owner::Script(&script), &id, what, fields.as_ref())?))?)?;
    }
    Ok(t)
}

/// Whose activity it is: a script's or a mod's.
#[derive(Clone, Copy)]
pub(crate) enum Owner<'a> {
    Script(&'a str),
    Mod(&'a str),
}

impl Owner<'_> {
    fn id(self, id: &str) -> String {
        match self {
            Owner::Script(script) => format!("{script}:{id}"),
            Owner::Mod(m) => format!("mod:{m}:{id}"),
        }
    }

    /// What a button named `name` runs: the script with the name as its input,
    /// or the mod's `activity_action` event.
    fn button(self, activity: &str, name: &str) -> String {
        match self {
            Owner::Script(script) => format!("script:{script}:{name}"),
            Owner::Mod(m) => format!("mod:{m}:@activity\n{activity}\n{name}"),
        }
    }
}

/// One `activity` message from a script or a mod, checked here so a mistake
/// fails in it with its line, as `nightsky.run` does. Ids are its own: two
/// scripts' "build" are two activities. A button's `name` comes back to a
/// script as its input (`script:<name>:<button>`), as a key's text does, and
/// to a mod as its `activity_action` event.
pub(crate) fn activity_message(owner: Owner, id: &str, what: &str, fields: Option<&mlua::Table>) -> mlua::Result<Value> {
    let bad = |why: String| mlua::Error::runtime(format!("nightsky.activity: {why}"));
    if id.trim().is_empty() || id.chars().count() > MOST_ID || id.contains(['\n', '\r']) {
        return Err(bad(format!("an id is 1 to {MOST_ID} characters on one line")));
    }
    let mut m = json!({ "op": "activity", "do": if what == "start" { "set" } else { what }, "id": owner.id(id) });
    let text = |v: &LuaValue, key: &str| -> mlua::Result<String> {
        match v {
            LuaValue::String(s) => Ok(s.to_str()?.chars().take(MOST_TEXT).collect()),
            _ => Err(bad(format!("{key} is text"))),
        }
    };
    let number = |v: &LuaValue, key: &str| -> mlua::Result<f64> {
        match v {
            LuaValue::Integer(n) => Ok(*n as f64),
            LuaValue::Number(n) if n.is_finite() => Ok(*n),
            _ => Err(bad(format!("{key} is a number"))),
        }
    };
    let allowed: &[&str] = match what {
        "start" | "set" => &["title", "detail", "value", "icon", "app", "kind", "phase", "progress", "percent", "seconds_left", "seconds_in", "stale_seconds", "quiet", "actions"],
        "end" => &["ok", "detail"],
        _ => &[],
    };
    if let Some(fields) = fields {
        for pair in fields.pairs::<String, LuaValue>() {
            let (key, value) = pair?;
            if !allowed.contains(&key.as_str()) {
                return Err(bad(format!("{what} doesn't take \"{key}\" (it takes {})", if allowed.is_empty() { "nothing more".to_string() } else { allowed.join(", ") })));
            }
            m[key.as_str()] = match key.as_str() {
                "kind" => match text(&value, &key)? {
                    k if KINDS.contains(&k.as_str()) => json!(k),
                    k => return Err(bad(format!("no kind \"{k}\" ({})", KINDS.join(", ")))),
                },
                "phase" => match text(&value, &key)? {
                    p if PHASES.contains(&p.as_str()) => json!(p),
                    p => return Err(bad(format!("no phase \"{p}\" ({}; finish ends it)", PHASES.join(", ")))),
                },
                k if ACTIVITY_TEXT.contains(&k) => json!(text(&value, k)?),
                k if ACTIVITY_NUMBERS.contains(&k) => json!(number(&value, k)?),
                "quiet" | "ok" => match value {
                    LuaValue::Boolean(b) => json!(b),
                    _ => return Err(bad(format!("{key} is true or false"))),
                },
                "actions" => {
                    let LuaValue::Table(list) = value else { return Err(bad("actions is a list of buttons".into())) };
                    let mut out = Vec::new();
                    for button in list.sequence_values::<mlua::Table>() {
                        out.push(activity_button(owner, id, &button?).map_err(bad)?);
                    }
                    if out.len() > 3 {
                        return Err(bad("at most three actions".into()));
                    }
                    json!(out)
                }
                _ => unreachable!("every allowed key is handled"),
            };
        }
    }
    if what == "start" && m.get("title").and_then(Value::as_str).is_none_or(|t| t.trim().is_empty()) {
        return Err(bad("start needs a title".into()));
    }
    Ok(m)
}

/// A button: `label`, an `icon`, and one of `run` (an action), `open` (a file
/// or address) or `name` (back to the script; `"hide"` puts it away).
fn activity_button(owner: Owner, activity: &str, b: &mlua::Table) -> Result<Value, String> {
    let get = |key: &str| -> Result<Option<String>, String> {
        match b.get::<LuaValue>(key).map_err(|e| e.to_string())? {
            LuaValue::Nil => Ok(None),
            LuaValue::String(s) => Ok(Some(s.to_str().map_err(|e| e.to_string())?.chars().take(MOST_TEXT).collect())),
            _ => Err(format!("a button's {key} is text")),
        }
    };
    let label = get("label")?.filter(|l| !l.trim().is_empty()).ok_or("each button needs a label")?;
    let mut out = json!({ "label": label });
    if let Some(icon) = get("icon")? {
        out["icon"] = json!(icon);
    }
    match (get("run")?, get("open")?, get("name")?) {
        (Some(run), None, None) => {
            Action::parse(&run)?;
            out["run"] = json!(run);
        }
        (None, Some(open), None) => out["open"] = json!(open),
        (None, None, Some(name)) if name == "hide" => out["name"] = json!("hide"),
        (None, None, Some(name)) if !name.is_empty() && !name.contains(['\n', '\r']) => out["run"] = json!(owner.button(activity, &name)),
        _ => return Err(format!("button \"{label}\" needs one of run, open or name")),
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex as StdMutex};

    fn harness(source: &str) -> (mlua::Result<Loaded>, Arc<StdMutex<Vec<Value>>>) {
        let sent = Arc::new(StdMutex::new(Vec::new()));
        let sink = sent.clone();
        let post: Rc<Post> = Rc::new(Box::new(move |m| sink.lock().unwrap().push(m)));
        (load("test", source, post), sent)
    }

    #[test]
    fn runs_actions_and_keeps_state() {
        let (script, sent) = harness("local n = 0\nreturn function(step)\n n += (step or 1)\n nightsky.keys('ctrl+c')\n nightsky.notify('n', tostring(n))\nend");
        let script = script.unwrap();
        script.function.call::<()>(2).unwrap();
        script.function.call::<()>(LuaValue::Nil).unwrap();
        let sent = sent.lock().unwrap();
        assert_eq!(sent[0], json!({ "op": "run", "action": "keys:ctrl+c" }));
        assert_eq!(sent[3]["text"], "3");
    }

    #[test]
    fn rejects_bad_actions_and_runaway_loops() {
        let (script, _) = harness("return function() nightsky.run('nope:x') end");
        assert!(script.unwrap().function.call::<()>(()).is_err());
        let (script, _) = harness("return function() while true do end end");
        let script = script.unwrap();
        script.deadline.set(Instant::now() + Duration::from_millis(50));
        let error = script.function.call::<()>(()).unwrap_err().to_string();
        assert!(error.contains("stopped"), "{error}");
        let (script, _) = harness("print('no function')");
        assert!(script.is_err());
    }

    #[test]
    fn a_script_cant_flood_the_app_or_eat_the_memory() {
        let (script, sent) = harness("return function() for i = 1, 1000 do nightsky.notify('n') end end");
        let error = script.unwrap().function.call::<()>(()).unwrap_err().to_string();
        assert!(error.contains("too much"), "{error}");
        assert_eq!(sent.lock().unwrap().len(), MOST_POSTS_A_SECOND as usize);
        let (script, _) = harness("return function() local t = {} for i = 1, 1000000 do t[i] = string.rep('x', 4096) end end");
        let error = script.unwrap().function.call::<()>(()).unwrap_err().to_string();
        assert!(error.contains("memory"), "{error}");
    }

    #[test]
    fn a_new_second_starts_the_count_again() {
        let start = Instant::now();
        let mut pace = Pace { since: start, posted: MOST_POSTS_A_SECOND };
        assert!(!pace.allows(start));
        assert!(pace.allows(start + Duration::from_secs(1)));
    }

    #[test]
    fn examples_run() {
        let (date, sent) = harness(EXAMPLES[0].1);
        date.unwrap().function.call::<()>(LuaValue::Nil).unwrap();
        let action = sent.lock().unwrap()[0]["action"].as_str().unwrap().to_string();
        assert!(action.starts_with("text:20") && action.len() == "text:2026-01-01".len(), "{action}");
        let (stepper, sent) = harness(EXAMPLES[1].1);
        let stepper = stepper.unwrap();
        for step in [1.0, 1.0, 1.0, -1.0] {
            stepper.function.call::<()>(step).unwrap();
        }
        assert_eq!(sent.lock().unwrap().last().unwrap()["title"], "Review");
        let (progress, sent) = harness(EXAMPLES[2].1);
        let progress = progress.unwrap();
        progress.function.call::<()>(1.0).unwrap();
        assert!(sent.lock().unwrap().is_empty(), "a turn with nothing going does nothing");
        progress.function.call::<()>(LuaValue::Nil).unwrap();
        for step in [1.0, 1.0, 1.0, -1.0] {
            progress.function.call::<()>(step).unwrap();
        }
        progress.function.call::<()>("finish").unwrap();
        let sent = sent.lock().unwrap();
        assert_eq!((sent[0]["do"].as_str(), sent[0]["id"].as_str(), sent[0]["actions"][0]["run"].as_str()), (Some("set"), Some("test:steps"), Some("script:test:finish")));
        assert_eq!(sent[4]["percent"], 20.0);
        assert_eq!(sent[5], json!({ "op": "activity", "do": "end", "id": "test:steps", "detail": "Finished at 20%" }));
    }

    #[test]
    fn a_script_starts_updates_and_ends_an_activity() {
        let (script, sent) = harness(
            "return function()
                nightsky.activity.start('build', { title = 'Build', kind = 'session', seconds_in = 0, quiet = false,
                    actions = { { label = 'Stop', icon = 'stop', name = 'stop' }, { label = 'Log', open = 'C:\\\\log.txt' }, { label = 'Away', name = 'hide' } } })
                nightsky.activity.update('build', { percent = 40, phase = 'needs_you' })
                nightsky.activity.finish('build', { ok = false, detail = 'Exit code 1' })
                nightsky.activity['end']('build')
                nightsky.activity.remove('build')
            end",
        );
        script.unwrap().function.call::<()>(()).unwrap();
        let sent = sent.lock().unwrap();
        assert_eq!(
            sent[0],
            json!({ "op": "activity", "do": "set", "id": "test:build", "title": "Build", "kind": "session", "seconds_in": 0.0, "quiet": false,
                "actions": [{ "label": "Stop", "icon": "stop", "run": "script:test:stop" }, { "label": "Log", "open": "C:\\log.txt" }, { "label": "Away", "name": "hide" }] })
        );
        assert_eq!(sent[1], json!({ "op": "activity", "do": "set", "id": "test:build", "percent": 40.0, "phase": "needs_you" }));
        assert_eq!(sent[2], json!({ "op": "activity", "do": "end", "id": "test:build", "ok": false, "detail": "Exit code 1" }));
        assert_eq!(sent[3], json!({ "op": "activity", "do": "end", "id": "test:build" }));
        assert_eq!(sent[4], json!({ "op": "activity", "do": "remove", "id": "test:build" }));
    }

    #[test]
    fn a_wrong_activity_fails_in_the_script() {
        for (call, says) in [
            ("nightsky.activity.start('x', { detail = 'no title' })", "needs a title"),
            ("nightsky.activity.update('x', { colour = 'red' })", "doesn't take \"colour\""),
            ("nightsky.activity.update('x', { kind = 'movie' })", "no kind"),
            ("nightsky.activity.update('x', { phase = 'done' })", "finish ends it"),
            ("nightsky.activity.update('x', { percent = 'lots' })", "is a number"),
            ("nightsky.activity.update('', { percent = 1 })", "an id is"),
            ("nightsky.activity.update('x', { actions = { { label = 'Go', run = 'nope:x' } } })", "unknown"),
            ("nightsky.activity.update('x', { actions = { { label = 'Go' } } })", "needs one of run, open or name"),
            ("nightsky.activity.update('x', { actions = { {label='a',name='a'}, {label='b',name='b'}, {label='c',name='c'}, {label='d',name='d'} } })", "at most three"),
            ("nightsky.activity.finish('x', { title = 'T' })", "doesn't take"),
        ] {
            let (script, sent) = harness(&format!("return function() {call} end"));
            let error = script.unwrap().function.call::<()>(()).unwrap_err().to_string();
            assert!(error.contains(says), "{call}: {error}");
            assert!(sent.lock().unwrap().is_empty(), "{call}: nothing was sent");
        }
        // Updates are paced with everything else it sends.
        let (script, sent) = harness("return function() for i = 1, 500 do nightsky.activity.update('x', { percent = i }) end end");
        assert!(script.unwrap().function.call::<()>(()).unwrap_err().to_string().contains("too much"));
        assert_eq!(sent.lock().unwrap().len(), MOST_POSTS_A_SECOND as usize);
    }
}