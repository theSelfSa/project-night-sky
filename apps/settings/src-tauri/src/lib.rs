//! Project Night Sky settings app: commands the UI calls, and a live feed of the
//! background app's status, dial presses and traces.

mod backup;
mod changes;
mod config;
mod look;
mod mod_import;
mod mods;
mod place;
mod report;
mod themes;
mod windhawk;

use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_updater::UpdaterExt;

type Reply = Result<Value, String>;

const IPC_PATIENCE: Duration = Duration::from_secs(6);
/// What this window may ask of the background app. Never `run`: a page that
/// went wrong must not be able to start things on your PC.
const WINDOW_OPS: [&str; 20] = ["look", "status", "pause", "resume", "edit_mode", "autostart", "theme_try", "theme_try_end", "reload_data", "desktops", "desktop", "usage", "usage_clear", "mods_status", "mod_restart", "wallpaper", "widgets", "cutout", "lock", "menu"];

fn window_may_send(message: &Value) -> bool {
    message.get("op").and_then(Value::as_str).is_some_and(|op| WINDOW_OPS.contains(&op))
}

/// Held through a change: commands run side by side, and each one reads,
/// changes and writes the file and the list of changes.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Stands for a file that can't be read at all: it's no settings, so nothing goes back to it.
const UNREADABLE: &str = "not readable [";

/// Loads, changes, checks and saves `nightsky.toml`; returns the new model.
fn edit(change: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<(), String>) -> Reply {
    edit_as("", change)
}

/// The same, named in the list of changes by what was done.
fn edit_as(what: &str, change: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<(), String>) -> Reply {
    let _turn = take_turn();
    edit_now(what, false, change)
}

fn take_turn() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner())
}

/// `set_up`: the lock screen is set up again, though the file has it on already.
fn edit_now(what: &str, set_up: bool, change: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<(), String>) -> Reply {
    let before = config::text()?;
    let mut doc: toml_edit::DocumentMut = before.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let was = config::lock_on(&doc) && !set_up;
    change(&mut doc)?;
    with_lock(was, config::lock_on(&doc), lock_tool, || {
        let after = config::save(&doc)?;
        Ok(answer(&doc, changes::history().keep(&before, &after, what)))
    })
}

/// The settings as the window gets them after a change, and the change's id
/// when it's one that can go back.
fn answer(doc: &toml_edit::DocumentMut, change: Option<u64>) -> Value {
    let mut model = config::model(doc);
    model["change"] = json!(change);
    model
}

fn lock_tool(what: &str) -> Result<(), String> {
    cli(&["lock", what]).map(|_| ())
}

/// Project Night Sky's lock screen is a line in the file and a program Windows starts, so
/// whatever changes the one does the other too: set up before it's saved as on,
/// and taken away once it's saved as off. A prompt that's declined then never
/// leaves it half on.
fn with_lock(was: bool, is: bool, tool: impl Fn(&str) -> Result<(), String>, save: impl FnOnce() -> Reply) -> Reply {
    if is && !was {
        tool("install")?;
    }
    let mut reply = save()?;
    if was && !is
        && let Err(why) = tool("remove")
    {
        reply["note"] = json!(format!("The lock screen is off, but still set up: {why}"));
    }
    Ok(reply)
}

/// After the whole file was replaced: the list of changes gets it, and a lock
/// screen that's now off is taken away. One that's on in a file from elsewhere
/// waits for you to set it up here.
fn replaced(before: &str, doc: &toml_edit::DocumentMut, what: &str) -> Reply {
    let was = before.parse().is_ok_and(|doc| config::lock_on(&doc));
    let after = config::text()?;
    with_lock(was, was && config::lock_on(doc), lock_tool, || Ok(answer(doc, changes::history().keep(before, &after, what))))
}

/// `nightsky ...` beside this app, with no window, and any error it reports.
fn cli(args: &[&str]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let cli = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("nightsky.exe");
    let done = std::process::Command::new(cli).args(args).creation_flags(NO_WINDOW).output().map_err(|e| e.to_string())?;
    if done.status.success() {
        Ok(String::from_utf8_lossy(&done.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&done.stderr).trim().trim_start_matches("nightsky: ").to_string())
    }
}

fn keys(step: &str) -> Result<String, String> {
    cli(&["keys", step])
}

/// Starts the background app. `nightsky start` goes through the scheduled task,
/// so it belongs to nothing that's running now.
#[tauri::command(async)]
fn start_daemon() -> Result<(), String> {
    cli(&["start"]).map(|_| ())
}

/// Closes it, however stuck it is, and Windows' own desktop is back.
#[tauri::command(async)]
fn close_daemon() -> Result<(), String> {
    cli(&["close"]).map(|_| ())
}

/// What a run that was ended by force, its guard with it, left put away: this
/// window is the first place you'd look. Nothing happens while one runs.
fn put_back_leftovers() {
    if nightsky_win::dock::taskbar_original().is_some() {
        let _ = std::thread::Builder::new().name("put-back".into()).spawn(|| cli(&["restore"]));
    }
}

#[tauri::command(async)]
fn keys_state() -> Result<String, String> {
    keys("status")
}

/// Waits on the Windows prompt, so it can't run on the UI's thread.
#[tauri::command(async)]
fn keys_set(on: bool) -> Result<String, String> {
    keys(if on { "install" } else { "remove" })?;
    keys("status")
}

#[tauri::command(async)]
fn lock_state() -> Result<String, String> {
    cli(&["lock", "status"])
}

/// Turns Project Night Sky's lock screen on or off, in Windows and in the file. On sets it
/// up again when it's on already, which puts right one that isn't running.
/// Waits on the Windows prompt.
#[tauri::command(async)]
fn lock_set(on: bool) -> Reply {
    let _turn = take_turn();
    let model = edit_now("", on, |doc| config::set_value(doc, &["lock".into(), "on".into()], Some(&Value::Bool(on))))?;
    Ok(serde_json::json!({ "state": lock_state()?, "model": model }))
}

/// Plays a design (none: the one that's next) full screen on the desktop. The
/// background app prepares it; the program starts from here, as only what's in
/// front may put another window there.
#[tauri::command(async)]
fn lock_try(design: Option<String>) -> Result<(), String> {
    let said = ask(&serde_json::json!({ "op": "lock", "do": "try", "design": design.unwrap_or_default() }))?;
    let said = &said["answer"];
    if said["ok"] != true {
        return Err(said["error"].as_str().unwrap_or("Project Night Sky couldn't prepare it").to_string());
    }
    let program = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("nightsky-lock.exe");
    std::process::Command::new(program).arg("try").spawn().map(|_| ()).map_err(|e| format!("nightsky-lock.exe didn't start: {e}"))
}

/// Whether an OBS password is kept for you.
#[tauri::command(async)]
fn obs_password_saved() -> bool {
    nightsky_win::credential::read(nightsky_win::credential::OBS).is_some()
}

/// Keeps the OBS password in Credential Manager, never in the settings file.
/// Nothing forgets it.
#[tauri::command(async)]
fn set_obs_password(password: String) -> Reply {
    use nightsky_win::credential;
    if password.is_empty() {
        credential::delete(credential::OBS);
    } else {
        credential::write(credential::OBS, &password)?;
    }
    edit(|doc| {
        config::take_obs_password(doc);
        Ok(())
    })
}

/// A password from before Credential Manager moves there. If that fails it
/// stays in the file, where it still works.
fn move_obs_password() {
    use nightsky_win::credential;
    if config::load().is_ok_and(|mut doc| config::take_obs_password(&mut doc).is_some()) {
        let _ = edit(|doc| match config::take_obs_password(doc) {
            Some(password) => credential::write(credential::OBS, &password),
            None => Ok(()),
        });
    }
}

#[tauri::command(async)]
fn get_model() -> Reply {
    config::load().map(|doc| config::model(&doc))
}

#[tauri::command(async)]
fn steam_games() -> Result<Vec<Value>, String> {
    config::load().map(|doc| config::steam_games(&doc))
}

/// `nightsky audio <what>`, and what it found. A check that finds a problem still has
/// something to say, so a failure is an answer here and not an error.
#[tauri::command(async)]
fn audio_tool(what: String) -> Result<String, String> {
    if !matches!(what.as_str(), "check" | "repair" | "test") {
        return Err("unknown audio tool".into());
    }
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let cli = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("nightsky.exe");
    let done = std::process::Command::new(cli).args(["audio", &what]).creation_flags(NO_WINDOW).output().map_err(|e| e.to_string())?;
    Ok(format!("{}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr)).trim().to_string())
}

const DUCKING_KEY: &str = "Software\\Microsoft\\Multimedia\\Audio";
const DUCKING: &str = "UserDuckingPreference";
/// Windows' own "do nothing" choice under Communications in its Sound settings.
const NO_DUCKING: u32 = 3;

/// Whether other sounds keep their volume during calls.
#[tauri::command(async)]
fn full_volume_in_calls() -> bool {
    nightsky_win::registry::dword(DUCKING_KEY, DUCKING) == Some(NO_DUCKING)
}

/// Off goes back to Windows' own default, which lowers other sounds by 80%.
#[tauri::command(async)]
fn set_full_volume_in_calls(on: bool) -> Result<(), String> {
    if on {
        nightsky_win::registry::set_dword(DUCKING_KEY, DUCKING, NO_DUCKING).map_err(|e| e.to_string())
    } else {
        nightsky_win::registry::delete(DUCKING_KEY, DUCKING);
        Ok(())
    }
}

/// Keys and buttons, as one change: `changes` is `[[key, value], …]`.
#[tauri::command(async)]
fn set_mapping(scope: String, changes: Vec<(String, Option<Value>)>, what: String) -> Reply {
    edit_as(&what, |doc| changes.iter().try_for_each(|(trigger, value)| config::set_mapping(doc, &scope, trigger, value.as_ref())))
}

/// Whether a shortcut is free. A mouse button always is: it's nobody else's to hold.
#[tauri::command(async)]
fn shortcut_free(trigger: String) -> bool {
    nightsky_win::hotkeys::Hotkey::parse(&trigger).is_none_or(nightsky_win::hotkeys::is_free)
}

/// What a key types on one of your keyboard layouts, if it types anything:
/// { layout, text }. A shortcut on it would take the character away.
#[tauri::command(async)]
fn shortcut_types(trigger: String) -> Option<Value> {
    let key = nightsky_win::hotkeys::Hotkey::parse(&trigger)?;
    key.typing(&nightsky_win::layouts::named()).map(|(layout, text)| json!({ "layout": layout, "text": text }))
}

#[tauri::command(async)]
fn set_control(context: String, control: String, value: Option<Value>, what: String) -> Reply {
    edit_as(&what, |doc| config::set_control(doc, &context, &control, value.as_ref()))
}

#[tauri::command(async)]
fn set_wheel(which: String, items: Option<Value>, what: String) -> Reply {
    edit_as(&what, |doc| config::set_wheel(doc, &which, items.as_ref()))
}

#[tauri::command(async)]
fn set_app(name: String, changes: Value, what: String) -> Reply {
    edit_as(&what, |doc| config::set_app(doc, &name, &changes))
}

#[tauri::command(async)]
fn add_app(name: String, exe: String, context: String, space_pauses: bool, what: String) -> Reply {
    edit_as(&what, |doc| config::add_app(doc, &name, &exe, &context, space_pauses))
}

#[tauri::command(async)]
fn add_site(title: String, context: String, what: String) -> Reply {
    edit_as(&what, |doc| config::add_site(doc, &title, &context))
}

#[tauri::command(async)]
fn remove_app(name: String, what: String) -> Reply {
    edit_as(&what, |doc| {
        config::remove_app(doc, &name);
        Ok(())
    })
}

#[tauri::command(async)]
fn set_value(path: Vec<String>, value: Option<Value>) -> Reply {
    edit(|doc| look::undoably(doc, |doc| config::set_value(doc, &path, value.as_ref())))
}

/// Several settings in one save, and one change to undo: `changes` is
/// `[[path, value], …]`, a null taking a setting out. `what` names it.
#[tauri::command(async)]
fn set_values(changes: Vec<(Vec<String>, Option<Value>)>, what: String) -> Reply {
    edit_as(&what, |doc| look::undoably(doc, |doc| changes.iter().try_for_each(|(path, value)| config::set_value(doc, path, value.as_ref()))))
}

/// Puts back what one change in the list had changed.
#[tauri::command(async)]
fn undo_change(id: u64) -> Reply {
    let _turn = take_turn();
    let text = config::text()?;
    let mut reply = changes::history().undo(&text, id, |new| {
        let doc: toml_edit::DocumentMut = new.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
        let was = config::load().is_ok_and(|doc| config::lock_on(&doc));
        with_lock(was, config::lock_on(&doc), lock_tool, || config::save_text(new).map(|()| config::model(&doc)))
    })?;
    // The list is the one without it.
    reply["changes"] = changes::history().list();
    Ok(reply)
}

/// What every setting is when nothing's chosen.
#[tauri::command(async)]
fn usual_settings() -> Value {
    config::usual()
}

/// Whether Windows has ever met a Project Night Sky dial: only then is it talked about.
#[tauri::command(async)]
fn dial_known() -> bool {
    let id = format!("{:04X}_PID&{:04X}", nightsky_device::VENDOR_ID, nightsky_device::PRODUCT_ID);
    nightsky_win::registry::machine_keys("SYSTEM\\CurrentControlSet\\Enum\\HID").iter().any(|k| k.to_ascii_uppercase().contains(&id))
}

/// Saves a change to the look.
#[tauri::command(async)]
fn look_keep(patch: Value, what: String) -> Reply {
    edit_as(&what, |doc| look::undoably(doc, |doc| look::change(doc, &patch)))
}

/// The look before the last change.
#[tauri::command(async)]
fn look_undo() -> Reply {
    edit_as("Your look: the one before", look::undo)
}

/// Asks where, then saves the look there as a vibe, named as its file is;
/// `None` when cancelled.
#[tauri::command]
fn vibe_save(window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    let owner = window.hwnd().ok().map(|h| h.0 as isize);
    let Some(target) = nightsky_win::apps::pick_save("My vibe.nightsky-vibe", owner) else { return Ok(None) };
    let name = std::path::Path::new(&target).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    std::fs::write(&target, look::pack(&config::load()?, &name, &themes::dir())?).map_err(|e| e.to_string())?;
    Ok(Some(target))
}

/// Reads a vibe, bringing in the themes it carries: its name, and the change
/// that puts it on.
#[tauri::command(async)]
fn vibe_open(text: String) -> Reply {
    look::unpack(&text, &themes::dir()).map(|(name, patch)| json!({ "name": name, "patch": patch }))
}

/// Every mod in the mods folder, checked, with its schema and values.
#[tauri::command(async)]
fn mods_list() -> Result<Vec<Value>, String> {
    Ok(mods::list(&config::load()?))
}

/// A mod on (with the permissions agreed to) or off.
#[tauri::command(async)]
fn set_mod_on(id: String, on: bool, granted: Vec<String>, what: String) -> Reply {
    edit_as(&what, |doc| mods::set_on(doc, &id, on, &granted))
}

/// One of a mod's settings, saved once it fits its schema (`None` resets it).
/// Says how it was changed to fit, if it was.
#[tauri::command(async)]
fn set_mod_value(id: String, key: String, value: Option<Value>, what: String) -> Result<Option<String>, String> {
    let mut note = None;
    edit_as(&what, |doc| {
        note = mods::set_value(doc, &id, &key, value.as_ref())?;
        Ok(())
    })?;
    Ok(note)
}

/// Project Night Sky's own features on the Mods page, each on or off as its own page has it.
#[tauri::command(async)]
fn mods_builtins() -> Result<Vec<Value>, String> {
    Ok(mods::builtins(&config::load()?))
}

/// One of Project Night Sky's own features on or off: the settings its own page has.
#[tauri::command(async)]
fn set_builtin(id: String, on: bool, what: String) -> Reply {
    edit_as(&what, |doc| mods::set_builtin(doc, &id, on))
}

/// Windhawk's mods and what each setting becomes in Project Night Sky, for the import sheet.
#[tauri::command(async)]
fn windhawk_scan() -> Result<Value, String> {
    Ok(windhawk::scan(&config::load()?))
}

/// Brings over the rows ticked on the import sheet (`<mod>/<row>`), and keeps the record.
#[tauri::command(async)]
fn windhawk_import(picks: Vec<String>) -> Reply {
    edit_as("From Windhawk: brought over", |doc| windhawk::import(doc, &picks).map(|_| ()))
}

/// Brings in a mod from a folder or a .zip, checked first. A mod already
/// there is replaced only with `replace` (else the error is `exists:<name>`).
#[tauri::command(async)]
fn import_mod(path: String, replace: bool) -> Result<Value, String> {
    mod_import::import(std::path::Path::new(&path), &mods::folder(), replace)
}

/// Takes a mod out: to the recycle bin, and its settings with it.
#[tauri::command(async)]
fn remove_mod(id: String, what: String) -> Reply {
    edit_as(&what, |doc| mods::remove(doc, &id))
}

/// How the island will name an action (or a knob turn), or why it is invalid.
#[tauri::command]
fn describe(text: String, turn: bool) -> Result<String, String> {
    use nightsky_engine::{Action, describe, describe_turn};
    let text = text.trim();
    if let Some(intent) = text.strip_prefix('@') {
        return Ok(intent.replace('_', " "));
    }
    if let Some(wheel) = text.strip_prefix("wheel:") {
        return Ok(format!("{wheel} wheel"));
    }
    if let Some(list) = text.strip_prefix("list:") {
        let mut c = list.chars();
        return Ok(c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default());
    }
    if text == "type" || text.starts_with("type:") {
        return Ok("Type".into());
    }
    if text == "switch" || text.starts_with("switch:") {
        return Ok("Switch".into());
    }
    match Action::parse(text) {
        Ok(a) if turn => {
            let (l, r) = a.as_turn();
            Ok(describe_turn(&l, &r))
        }
        Ok(a) => Ok(describe(&a)),
        Err(e) => Action::parse_turn(text).map(|(l, r)| describe_turn(&l, &r)).map_err(|_| e),
    }
}

/// Open windows, one row per app, for "Add an app".
#[tauri::command]
fn windows() -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    let mut list: Vec<Value> = nightsky_win::focus::top_windows()
        .into_iter()
        .filter(|(exe, _)| !exe.eq_ignore_ascii_case("nightsky-settings.exe") && seen.insert(exe.to_lowercase()))
        .map(|(exe, title)| json!({ "exe": exe, "title": title }))
        .collect();
    list.sort_by_key(|v| v["exe"].as_str().unwrap_or_default().to_lowercase());
    list
}

/// Every app in the Start menu, for "Add an app" on the Launch page.
#[tauri::command(async)]
fn installed_apps() -> Vec<Value> {
    nightsky_win::apps::installed().into_iter().map(|(name, path)| json!({ "name": name, "path": path })).collect()
}

/// Windows' Open dialog for a program or picture (or a folder); `None` when cancelled.
#[tauri::command]
fn pick_path(window: tauri::WebviewWindow, folder: bool) -> Option<String> {
    let owner = window.hwnd().ok().map(|h| h.0 as isize);
    nightsky_win::apps::pick(folder, owner)
}

/// Sends one message to the background app; returns its reply for `status`.
/// A stuck background app costs a helper thread, never this window.
#[tauri::command(async)]
fn ipc(message: Value) -> Reply {
    if !window_may_send(&message) {
        return Err("Settings can't ask for that".to_string());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("nightsky-ask".into()).spawn(move || {
        let _ = tx.send(ask(&message));
    }).map_err(|e| e.to_string())?;
    rx.recv_timeout(IPC_PATIENCE).unwrap_or_else(|_| Err("Project Night Sky isn't answering".to_string()))
}

/// The next wallpaper, or the picker on the desktop. These two and nothing
/// else that's done there: `run` itself is never this window's to ask for.
#[tauri::command(async)]
fn wallpaper_go(to: String) -> Result<(), String> {
    ask(&wallpaper_ask(&to)?).map(|_| ())
}

fn wallpaper_ask(to: &str) -> Result<Value, String> {
    match to {
        "next" | "pick" => Ok(json!({ "op": "run", "action": format!("wallpaper:{to}") })),
        _ => Err("Settings can't ask for that".to_string()),
    }
}

fn ask(message: &Value) -> Reply {
    let mut client = nightsky_ipc::Client::connect("settings-command").map_err(|_| "Project Night Sky is not running".to_string())?;
    client.send(message).map_err(|e| e.to_string())?;
    if matches!(message.get("op").and_then(Value::as_str), Some("status" | "desktops" | "usage" | "usage_clear" | "mods_status" | "wallpaper" | "widgets" | "lock" | "menu")) {
        return client.recv().map_err(|e| e.to_string()).map(|r| r.unwrap_or(Value::Null));
    }
    Ok(Value::Null)
}

/// Asks where, then writes one backup file there; `None` when cancelled.
#[tauri::command]
fn export_settings(window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    let text = backup::pack()?;
    let owner = window.hwnd().ok().map(|h| h.0 as isize);
    let Some(target) = nightsky_win::apps::pick_save("Project Night Sky.nightsky-backup", owner) else { return Ok(None) };
    std::fs::write(&target, text).map_err(|e| e.to_string())?;
    Ok(Some(target))
}

/// What an import would run, for you to see first.
#[tauri::command]
fn import_preview(text: String) -> Result<Vec<String>, String> {
    backup::preview(&text)
}

/// Replaces your settings with a backup or a settings file, after checking it.
#[tauri::command(async)]
fn import_settings(text: String) -> Reply {
    let _turn = take_turn();
    let before = config::text().unwrap_or_else(|_| UNREADABLE.into());
    let doc = backup::restore(&text)?;
    // It may have brought widgets, which Project Night Sky has in hand while it runs.
    let _ = ask(&json!({ "op": "widgets", "do": "reload" }));
    replaced(&before, &doc, "Settings brought in from a file")
}

/// Back to the built-in mapping (a copy of your file stays in `backups`).
#[tauri::command(async)]
fn reset_all() -> Reply {
    let _turn = take_turn();
    let before = config::text().unwrap_or_else(|_| UNREADABLE.into());
    let doc = config::fresh(&before);
    config::back_up("reset")?;
    config::save(&doc)?;
    replaced(&before, &doc, "Everything: as it came")
}

/// Puts back the last copy of your settings that works.
#[tauri::command(async)]
fn restore_settings() -> Reply {
    let _turn = take_turn();
    let before = config::text().unwrap_or_else(|_| UNREADABLE.into());
    let doc = config::restore()?;
    replaced(&before, &doc, "Settings: the last copy that worked")
}

#[tauri::command]
fn config_stamp() -> u64 {
    config::stamp()
}

#[tauri::command]
fn theme_list() -> Value {
    themes::list()
}

/// What a theme being edited comes to, without saving it.
#[tauri::command]
fn theme_check(id: String, json: String, mode: Option<String>) -> Reply {
    themes::check(&id, &json, mode.as_deref())
}

#[tauri::command]
fn theme_fix(id: String, json: String, mode: Option<String>) -> Reply {
    themes::fix(&id, &json, mode.as_deref())
}

#[tauri::command]
fn theme_simple(choices: Value) -> Reply {
    themes::simple(&choices)
}

#[tauri::command]
fn theme_save(id: String, json: String) -> Reply {
    themes::save(&id, &json)
}

/// A new theme of your own, starting as `from`; returns its id.
#[tauri::command]
fn theme_create(from: String, name: String) -> Result<String, String> {
    themes::create(&from, &name)
}

#[tauri::command]
fn theme_remove(id: String) -> Reply {
    themes::remove(&id)
}

#[tauri::command]
fn theme_aside() -> Value {
    themes::aside()
}

/// A theme that was set aside back among yours; returns its id.
#[tauri::command]
fn theme_restore(folder: String) -> Result<String, String> {
    themes::bring_back(&folder)
}

#[tauri::command]
fn theme_history(id: String) -> Value {
    themes::history(&id)
}

#[tauri::command]
fn theme_export(window: tauri::WebviewWindow, id: String) -> Result<Option<String>, String> {
    let owner = window.hwnd().ok().map(|h| h.0 as isize);
    let Some(target) = nightsky_win::apps::pick_save(&format!("{id}.nightsky-theme"), owner) else { return Ok(None) };
    themes::export(&id, &target)?;
    Ok(Some(target))
}

#[tauri::command]
fn theme_import(text: String) -> Result<String, String> {
    themes::import(&text)
}

#[tauri::command]
fn theme_prompt(mood: String) -> String {
    themes::prompt(&mood)
}

/// A wallpaper as a small picture (a data URL): this window draws on the
/// processor, so a whole 4K photo for a tile would be felt.
#[tauri::command(async)]
fn wall_preview(path: String) -> Result<String, String> {
    use base64::Engine as _;
    if !std::path::Path::new(&path).extension().is_some_and(|e| ["jpg", "jpeg", "png", "gif", "webp", "bmp", "jxr", "tif", "tiff", "heic", "avif"].iter().any(|k| e.eq_ignore_ascii_case(k))) {
        return Err("not a picture".into());
    }
    let bytes = nightsky_win::picture::small_jpg(&path, 900)?;
    Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// `nightsky.exe` beside this app. Forward slashes read the same in every shell
/// and need no escaping in a settings file.
#[tauri::command]
fn nightsky_path() -> Result<String, String> {
    let cli = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("nightsky.exe");
    Ok(cli.display().to_string().replace('\\', "/"))
}

/// What Windows may open for this window: web pages and its own Settings app.
fn opens_as_link(target: &str) -> bool {
    target.starts_with("https://") || target.starts_with("ms-settings:")
}

#[tauri::command]
fn open(what: String) {
    let file = config::path();
    match what.as_str() {
        "themes" => themes::open_folder(),
        "settings" => {
            nightsky_win::shell::open_with("notepad.exe", Some(&format!("\"{}\"", file.display())));
        }
        "folder" => {
            if let Some(dir) = file.parent() {
                nightsky_win::shell::open(&dir.display().to_string());
            }
        }
        "scripts" => {
            if let Some(dir) = file.parent() {
                let scripts = dir.join("scripts");
                let _ = std::fs::create_dir_all(&scripts);
                nightsky_win::shell::open(&scripts.display().to_string());
            }
        }
        "mods" => {
            let mods = mods::folder();
            let _ = std::fs::create_dir_all(&mods);
            nightsky_win::shell::open(&mods.display().to_string());
        }
        // Night Sky Files, beside this program.
        "files" => {
            if let Ok(here) = std::env::current_exe() {
                nightsky_win::shell::open(&here.with_file_name("nightsky-files.exe").display().to_string());
            }
        }
        // The notices the installer puts beside this program; a build that isn't installed has none.
        "licences" => {
            if let Some(file) = std::env::current_exe().ok().map(|here| here.with_file_name("licences").join("THIRD-PARTY-NOTICES.md")).filter(|f| f.is_file()) {
                nightsky_win::shell::open_with("notepad.exe", Some(&format!("\"{}\"", file.display())));
            }
        }
        "log" => {
            let log = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_default().join("Project Night Sky").join("nightsky.log");
            nightsky_win::shell::open_with("notepad.exe", Some(&format!("\"{}\"", log.display())));
        }
        link if opens_as_link(link) => {
            nightsky_win::shell::open(link);
        }
        _ => {}
    }
}

/// An update found by `update_check`, waiting for you to say yes.
struct Pending(tauri::async_runtime::Mutex<Option<tauri_plugin_updater::Update>>);

/// The page this window was opened at, by `--page <route>`, until the page asks for it.
struct Wanted(Mutex<Option<String>>);

/// `--page <route>` among a launch's words: where Project Night Sky's Start sends you,
/// as `page`, `page/tab` or `page/tab#row title` (`look/themes#Mouse pointers`).
/// `--page=<route>` works too. The route is checked by the page, which knows them.
fn page_arg<S: AsRef<str>>(args: &[S]) -> Option<String> {
    let mut words = args.iter().map(AsRef::as_ref);
    while let Some(word) = words.next() {
        let route = match word.strip_prefix("--page") {
            Some("") => words.next(),
            Some(rest) => rest.strip_prefix('='),
            None => continue,
        };
        return route.map(str::trim).filter(|r| !r.is_empty() && r.len() <= 200).map(str::to_string);
    }
    None
}

/// Whether a launch asks for the widget editor's side panel: Project Night Sky opens it
/// with the editor.
fn asks_for_widgets<S: AsRef<str>>(args: &[S]) -> bool {
    args.iter().any(|a| a.as_ref() == "--widgets")
}

/// One of this program's windows, made now if it isn't there. On Windows it
/// can't be made while the window thread handles something else.
fn window_of(app: &AppHandle, label: &str) -> Option<WebviewWindow> {
    if let Some(window) = app.get_webview_window(label) {
        return Some(window);
    }
    let config = app.config().app.windows.iter().find(|w| w.label == label)?;
    let window = WebviewWindowBuilder::from_config(app, config).and_then(WebviewWindowBuilder::build).ok()?;
    if label == "main" {
        place::restore(&window);
    }
    Some(window)
}

/// Puts the widget editor's side panel where its page wants it, above the
/// editor and without taking the keyboard from it.
#[tauri::command(async)]
fn widgets_place(window: WebviewWindow, at: (i32, i32, i32, i32), shown: bool) {
    if window.label() == "widgets"
        && let Ok(hwnd) = window.hwnd()
    {
        nightsky_win::window::stand(hwnd.0 as isize, at, shown);
    }
}

/// The page asked for at launch, once.
#[tauri::command]
fn wanted_page(wanted: tauri::State<'_, Wanted>) -> Option<String> {
    wanted.0.lock().unwrap_or_else(|p| p.into_inner()).take()
}

/// The newer version on offer, if there is one.
#[tauri::command]
async fn update_check(app: AppHandle, pending: tauri::State<'_, Pending>) -> Result<Option<String>, String> {
    let found = app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())?;
    let version = found.as_ref().map(|u| u.version.clone());
    *pending.0.lock().await = found;
    Ok(version)
}

/// Downloads the update, checks its signature and runs its installer, which
/// stops Project Night Sky, replaces it and starts it again.
#[tauri::command]
async fn update_install(pending: tauri::State<'_, Pending>) -> Result<(), String> {
    let update = pending.0.lock().await.take().ok_or("there's no update waiting")?;
    update.download_and_install(|_, _| {}, || {}).await.map_err(|e| e.to_string())
}

/// What to send when something's wrong: versions, state and the recent log,
/// without what's private (see [`report`]).
#[tauri::command(async)]
fn diagnostics() -> String {
    let status = ask(&json!({ "op": "status" }));
    let windows = nightsky_win::registry::text("Software\\Microsoft\\Windows NT\\CurrentVersion", "DisplayVersion").unwrap_or_default();
    let log = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_default().join("Project Night Sky").join("nightsky.log");
    let log = std::fs::read(log).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    report::write(&windows, status, &log, &home)
}

/// Forwards status, dial presses and traces to the window; reconnects when
/// the background app restarts.
fn listen(app: AppHandle) {
    loop {
        if let Ok(mut client) = nightsky_ipc::Client::connect("settings") {
            let _ = client.send(&json!({ "op": "subscribe", "topics": ["status", "input", "trace", "widgets"] }));
            let _ = client.send(&json!({ "op": "status" }));
            while let Ok(Some(message)) = client.recv() {
                let _ = app.emit("nightsky", message);
            }
        }
        let _ = app.emit("nightsky", json!({ "type": "offline" }));
        std::thread::sleep(Duration::from_secs(2));
    }
}

pub fn run() {
    let built = tauri::Builder::default()
        // A second launch (tray, first run, Start) brings this window forward
        // instead, at the page it asked for.
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            let app = app.clone();
            let _ = std::thread::Builder::new().name("nightsky-window".into()).spawn(move || {
                if asks_for_widgets(&args) {
                    // Its page shows it, when it knows where.
                    window_of(&app, "widgets");
                    return;
                }
                let there = app.get_webview_window("main").is_some();
                if let Some(route) = page_arg(&args) {
                    if there {
                        let _ = app.emit("page", route);
                    } else {
                        *app.state::<Wanted>().0.lock().unwrap_or_else(|p| p.into_inner()) = Some(route);
                    }
                }
                // A new one shows itself once it's drawn.
                if let Some(window) = window_of(&app, "main").filter(|_| there) {
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            });
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Pending(tauri::async_runtime::Mutex::new(None)))
        .manage(Wanted(Mutex::new(page_arg(&std::env::args().collect::<Vec<_>>()))))
        .setup(|app| {
            let first = if asks_for_widgets(&std::env::args().collect::<Vec<_>>()) { "widgets" } else { "main" };
            window_of(app.handle(), first).ok_or("its window can't be made")?;
            put_back_leftovers();
            let handle = app.handle().clone();
            std::thread::Builder::new().name("nightsky-listen".into()).spawn(move || listen(handle))?;
            std::thread::Builder::new().name("nightsky-obs-password".into()).spawn(move_obs_password)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" && matches!(event, WindowEvent::CloseRequested { .. }) {
                place::remember(window);
            }
        })
        .invoke_handler(tauri::generate_handler![
            mods_list,
            set_mod_on,
            set_mod_value,
            mods_builtins,
            set_builtin,
            import_mod,
            remove_mod,
            windhawk_scan,
            windhawk_import,
            update_check,
            update_install,
            diagnostics,
            start_daemon,
            close_daemon,
            obs_password_saved,
            set_obs_password,
            keys_state,
            keys_set,
            lock_state,
            lock_set,
            lock_try,
            get_model,
            steam_games,
            set_control,
            set_mapping,
            shortcut_free,
            shortcut_types,
            audio_tool,
            full_volume_in_calls,
            set_full_volume_in_calls,
            set_wheel,
            set_app,
            add_app,
            add_site,
            remove_app,
            set_value,
            set_values,
            undo_change,
            usual_settings,
            wallpaper_go,
            dial_known,
            describe,
            windows,
            installed_apps,
            pick_path,
            ipc,
            export_settings,
            import_preview,
            import_settings,
            reset_all,
            restore_settings,
            config_stamp,
            theme_list,
            theme_check,
            theme_fix,
            theme_simple,
            theme_save,
            theme_create,
            theme_remove,
            theme_aside,
            theme_restore,
            theme_history,
            look_keep,
            look_undo,
            vibe_save,
            vibe_open,
            theme_export,
            theme_import,
            theme_prompt,
            wall_preview,
            nightsky_path,
            wanted_page,
            widgets_place,
            open
        ])
        .run(tauri::generate_context!());
    if let Err(e) = built {
        nightsky_win::shell::alert("Night Sky Settings couldn't start", &format!("{e}\n\nReinstalling Project Night Sky usually fixes this."));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_pages_and_windows_settings_open_as_links() {
        assert!(opens_as_link("https://example.com"));
        assert!(opens_as_link("ms-settings:bluetooth"));
        assert!(!opens_as_link("C:\\Windows\\notepad.exe"));
        assert!(!opens_as_link("http://example.com"));
    }

    #[test]
    fn a_launch_can_ask_for_a_page() {
        let page = |args: &[&str]| page_arg(args);
        assert_eq!(page(&["nightsky-settings.exe", "--page", "look/themes"]).as_deref(), Some("look/themes"));
        assert_eq!(page(&["nightsky-settings.exe", "--page", "look/themes#Mouse pointers"]).as_deref(), Some("look/themes#Mouse pointers"));
        assert_eq!(page(&["nightsky-settings.exe", "--page=desktop"]).as_deref(), Some("desktop"));
        assert_eq!(page(&["nightsky-settings.exe", "--page", " sound "]).as_deref(), Some("sound"));
        // Nothing asked, nothing after it, or something else entirely.
        assert_eq!(page(&["nightsky-settings.exe"]), None);
        assert_eq!(page(&["nightsky-settings.exe", "--page"]), None);
        assert_eq!(page(&["nightsky-settings.exe", "--page", ""]), None);
        assert_eq!(page(&["nightsky-settings.exe", "--pages", "look"]), None);
        assert_eq!(page(&["nightsky-settings.exe", "--page", &"x".repeat(300)]), None, "a route is short");
    }

    #[test]
    fn the_side_panel_is_asked_for_by_name() {
        assert!(asks_for_widgets(&["nightsky-settings.exe", "--widgets"]));
        assert!(!asks_for_widgets(&["nightsky-settings.exe", "--page", "widgets"]) && !asks_for_widgets(&["nightsky-settings.exe"]));
    }

    #[test]
    fn the_window_can_send_only_what_it_needs() {
        assert!(window_may_send(&json!({ "op": "status" })));
        assert!(window_may_send(&json!({ "op": "theme_try", "json": "{}" })));
        assert!(window_may_send(&json!({ "op": "reload_data" })));
        assert!(window_may_send(&json!({ "op": "desktops" })));
        assert!(window_may_send(&json!({ "op": "usage", "top": 12 })));
        assert!(window_may_send(&json!({ "op": "usage_clear" })));
        assert!(window_may_send(&json!({ "op": "widgets", "do": "edit" })));

        assert!(window_may_send(&json!({ "op": "desktop", "do": "rename", "index": 0, "name": "Work" })));
        assert!(!window_may_send(&json!({ "op": "run", "action": "exec:cmd" })));
        assert!(!window_may_send(&json!({ "op": "run", "action": "wallpaper:next" })), "only through its own command");
        for to in ["next", "pick"] {
            let asked = wallpaper_ask(to).unwrap();
            assert_eq!(asked["op"], "run");
            nightsky_engine::Action::parse(asked["action"].as_str().unwrap()).unwrap();
        }
        for to in ["", "previous", "set:Work", "next\",\"op", "exec:cmd", "Next"] {
            assert!(wallpaper_ask(to).is_err(), "{to}");
        }
        assert!(!window_may_send(&json!({ "op": "quit" })));
        assert!(!window_may_send(&json!({ "text": "no op" })));
    }

    #[test]
    fn the_lock_screen_is_set_up_before_its_on_and_taken_away_after_its_off() {
        let run = |was: bool, is: bool, refuse: bool| {
            let done = std::cell::RefCell::new(Vec::new());
            let reply = with_lock(
                was,
                is,
                |what| {
                    done.borrow_mut().push(what.to_string());
                    if refuse { Err("declined".into()) } else { Ok(()) }
                },
                || {
                    done.borrow_mut().push("save".into());
                    Ok(json!({}))
                },
            );
            (done.into_inner().join(" "), reply)
        };
        assert_eq!(run(false, true, false), ("install save".into(), Ok(json!({}))));
        assert_eq!(run(true, false, false), ("save remove".into(), Ok(json!({}))));
        assert_eq!(run(true, true, false).0, "save");
        assert_eq!(run(false, false, false).0, "save");
        // Declined: never on without it, and off is off though it's still there.
        assert_eq!(run(false, true, true), ("install".into(), Err("declined".into())));
        let (done, reply) = run(true, false, true);
        assert_eq!(done, "save remove");
        assert!(reply.unwrap()["note"].as_str().unwrap().contains("declined"));
    }

    #[test]
    fn the_cli_path_has_no_backslashes() {
        let path = nightsky_path().unwrap();
        assert!(path.ends_with("/nightsky.exe") && !path.contains('\\'), "{path}");
    }
}
