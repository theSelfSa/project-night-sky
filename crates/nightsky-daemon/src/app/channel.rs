//! The local channel: messages from the settings app, extensions, hooks,
//! scripts and the command line.

use std::ffi::c_void;
use std::sync::atomic::Ordering;

use nightsky_engine::{Action, Effect, SwitchOp};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

use nightsky_ipc::{ClientId, Value, json};

use super::actions::MOST_TIMER_MINUTES;
use super::{App, SETTINGS_EXE, WINDOW, WM_APP_IPC, autostart};
use crate::island::{DockCommand, Show, StartCommand, Tone};
use crate::{log, script};

/// What waits for the UI thread.
enum Queued {
    /// A message from the local channel or a script.
    Message(ClientId, String, Value),
    /// A click on the dock or one of its panels.
    Dock(DockCommand),
    /// What Start said: a line to answer, a row to run, that it closed.
    Start(StartCommand),
    /// Start's slow sources have been read.
    StartRead,
    /// Files found for what Start's line reads, or a typed path's folder.
    Files(super::start_files::Came),
    /// Something came or went in Downloads while Start is open.
    Downloads,
    /// The clipboard history was read: how it went, and its texts.
    Clips(nightsky_win::clipboard::history::Status, Vec<nightsky_win::clipboard::history::Item>),
    /// What the wallpaper picker said.
    WallPick(crate::island::WallSaid),
    /// What was done on all windows at once.
    Overview(crate::island::OverSaid),
    /// What the wall thread said.
    Wall(crate::wall::Says),
    /// What a menu said.
    Menu(crate::island::menu::MenuSaid),
    /// What the clipboard panel or the shortcut sheet said.
    Board(crate::island::board::BoardSaid),
    /// What the menu helper said.
    MenuHelper(crate::menu_helper::Heard),
    LockPlays,
    /// What everyday wallpapers decided.
    Everyday(crate::everyday::Do),
}

static QUEUE: std::sync::Mutex<Vec<Queued>> = std::sync::Mutex::new(Vec::new());

fn post(item: Queued) {
    let mut queue = QUEUE.lock().unwrap_or_else(|p| p.into_inner());
    let wake = queue.is_empty();
    queue.push(item);
    drop(queue);
    if wake {
        let window = HWND(WINDOW.load(Ordering::Acquire) as *mut c_void);
        // SAFETY: posting to our own window.
        let _ = unsafe { PostMessageW(Some(window), WM_APP_IPC, WPARAM(0), LPARAM(0)) };
    }
}

/// Hands a message to the UI thread (from the local channel or a script).
pub(super) fn enqueue(client: ClientId, kind: &str, message: Value) {
    post(Queued::Message(client, kind.to_string(), message));
}

/// Project Night Sky's lock screen shows the live wallpaper, or stopped.
pub(super) fn enqueue_lock_plays() {
    post(Queued::LockPlays);
}

/// Hands a click on the dock to the UI thread.
pub(super) fn enqueue_dock(command: DockCommand) {
    post(Queued::Dock(command));
}

/// Hands what Start said to the UI thread.
pub(super) fn enqueue_start(command: StartCommand) {
    post(Queued::Start(command));
}

/// Tells the UI thread Start's slow sources are read.
pub(super) fn enqueue_start_read() {
    post(Queued::StartRead);
}

/// Hands what the file finder found to the UI thread.
pub(super) fn enqueue_files(came: super::start_files::Came) {
    post(Queued::Files(came));
}

/// Tells the UI thread Downloads changed.
pub(super) fn enqueue_downloads() {
    post(Queued::Downloads);
}

/// Hands what the wallpaper picker said to the UI thread.
pub(super) fn enqueue_wall_pick(said: crate::island::WallSaid) {
    post(Queued::WallPick(said));
}

/// Hands what was done on all windows at once to the UI thread.
pub(super) fn enqueue_overview(said: crate::island::OverSaid) {
    post(Queued::Overview(said));
}

/// Hands what a menu said to the UI thread.
pub(super) fn enqueue_menu(said: crate::island::menu::MenuSaid) {
    post(Queued::Menu(said));
}

/// Hands what a board said to the UI thread.
pub(super) fn enqueue_board(said: crate::island::board::BoardSaid) {
    post(Queued::Board(said));
}

/// Hands what the menu helper said to the UI thread.
pub(super) fn enqueue_menu_helper(heard: crate::menu_helper::Heard) {
    post(Queued::MenuHelper(heard));
}

/// Hands what the wall thread said to the UI thread.
pub(super) fn enqueue_wall(says: crate::wall::Says) {
    post(Queued::Wall(says));
}

/// Hands what everyday wallpapers decided to the UI thread.
pub(super) fn enqueue_everyday(d: crate::everyday::Do) {
    post(Queued::Everyday(d));
}

/// Hands the clipboard history's read to the UI thread.
pub(super) fn enqueue_clips(status: nightsky_win::clipboard::history::Status, items: Vec<nightsky_win::clipboard::history::Item>) {
    post(Queued::Clips(status, items));
}

/// What a widget, or the editor on the desktop, asks of the UI thread.
pub(super) fn enqueue_widgets(message: Value) {
    enqueue(0, "widgets", message);
}

impl App {
    pub(super) fn broadcast(&self, topic: &str, message: &Value) {
        if let Some(ipc) = &self.ipc {
            ipc.broadcast(topic, message);
        }
    }

    /// Whether anyone listens to `topic`, to save making what nobody reads.
    pub(super) fn listened_to(&self, topic: &str) -> bool {
        self.ipc.as_ref().is_some_and(|ipc| ipc.has_subscribers(topic))
    }

    /// Dial presses select controls in the settings app instead of acting.
    pub(super) fn editing(&self) -> bool {
        self.edit_mode && self.focus.front.exe.eq_ignore_ascii_case(SETTINGS_EXE)
    }

    pub(super) fn status_json(&self) -> Value {
        json!({
            "type": "status",
            "connected": self.device.connected.load(Ordering::Acquire),
            "paused": self.paused(),
            "profile": self.engine.profile_name(),
            "context": self.engine.context_name(),
            // What the right lower key opens here, as its title says it.
            "app_wheel": self.engine.app_wheel_title(),

            "battery": Some(self.device.battery.load(Ordering::Acquire)).filter(|b| *b <= 100),
            "focus": { "exe": self.focus.front.exe, "title": self.focus.front.title, "url": self.focus.front.url },
            "clients": self.ipc.as_ref().map(|i| i.kinds()).unwrap_or_default(),
            "autostart": autostart::enabled(),
            "version": env!("CARGO_PKG_VERSION"),
            "uptime_s": self.start.elapsed().as_secs(),
            "memory_kb": private_kb(),
            "heap_kb": heap_kb(),
            "scripts": script::folder().display().to_string(),
            "shortcuts_taken": self.shortcuts.taken(),
            "shortcuts_typing": self.shortcuts.typing(),
            "win_key": self.win_key_json(),
            "window_effects": self.fly.status_json(),
            "wallpaper": self.wall.status_json(),
            "look": crate::vibe::status_json(self.engine.config()),
            "desk": self.desk.status_json(),
            "cutout": crate::desk::cutout::status_json(),
            "wallpapers": self.everyday.service.as_ref().map(crate::everyday::Service::status),
            "glass": self.glass.status_json(),
            // Project Night Sky's switcher holds off its keys while Windhawk's Flip 3D mod is on.
            "switcher": self.switcher_status(),
            // Windhawk's taskbar mods that are on: while one is, the dock holds off for Windows' taskbar.
            "dock": { "windhawk": super::dock_host::windhawk_taskbar() },
            // Every Windhawk mod Project Night Sky knows that's on, and the features each holds off.
            "windhawk": super::windhawk_hold::status(),
            // Windhawk's own island mods that are on; while one is, Project Night Sky's island holds off.
            "island": { "windhawk": super::island_windhawk::windhawk_island(), "held": super::island_windhawk::held() },
        })
    }

    /// The Win key for Start, for `nightsky status`: whether it's on, Project Night Sky
    /// Keys (the administrator helper), the last press as the hook heard it,
    /// and what the guard against Windows' own Start last found.
    fn win_key_json(&self) -> Value {
        use nightsky_win::alt_tab as keys;
        let helper = if nightsky_win::admin_keys::running() {
            "running"
        } else if nightsky_win::shell::program_files().is_some_and(|p| p.join("Project Night Sky").join("nightsky-keys.exe").exists()) {
            "installed"
        } else {
            "off"
        };
        let press = keys::last_press().map(|(p, ago)| json!({ "ago_ms": ago, "kind": p.kind.name(), "lost": p.lost }));
        let guard = keys::last_guard().map(|(did, ago)| json!({ "ago_ms": ago, "did": did.name() }));
        json!({
            "on": super::start::win_key_on(self.engine.config()),
            // Windows' Start has the key while one runs.
            "screen_reader": nightsky_win::input::screen_reader(),
            // Where Start is taken: in explorer, or by the keyboard hook.
            "path": if nightsky_win::shell_start::live() { "shell" } else { "hook" },
            "shell": shell_json(&nightsky_win::shell_start::status()),
            "helper": helper,
            // Win+A for Quick Settings: taken by the keyboard hook now.
            "win_a": keys::quick_taken(),
            // Win+W for the next wallpaper.
            "win_w": keys::wall_taken(),
            "last_press": press,
            "guard": guard,
        })
    }

    /// What came in for the UI thread: messages from the settings app,
    /// extensions, hooks and the command line, and clicks on the dock.
    pub(super) fn on_ipc(&mut self) {
        let queued = std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|p| p.into_inner()));
        for item in queued {
            match item {
                Queued::Message(client, kind, message) => self.on_message(client, &kind, &message),
                Queued::Dock(command) => self.on_dock(command),
                Queued::Start(command) => self.on_start(command),
                Queued::StartRead => self.on_start_read(),
                Queued::Files(came) => self.on_files(came),
                Queued::Downloads => self.on_downloads_folder(),
                Queued::Clips(status, items) => self.on_clips(status, items),
                Queued::WallPick(said) => self.on_wall_pick(said),
                Queued::Overview(said) => self.on_overview(said),
                Queued::Wall(says) => self.on_wall(says),
                Queued::Menu(said) => self.on_menu(said),
                Queued::Board(said) => self.on_board(said),
                Queued::MenuHelper(heard) => self.on_menu_helper(heard),
                Queued::LockPlays => self.wall_playback_changed(),
                Queued::Everyday(d) => self.on_everyday(d),
            }
        }
        self.schedule_tick();
    }

    fn on_message(&mut self, client: ClientId, kind: &str, message: &Value) {
        let op = message.get("op").and_then(Value::as_str).unwrap_or_default();
        let text = |key: &str| message.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        match op {
            "status" => {
                if let Some(ipc) = &self.ipc {
                    ipc.send(client, &self.status_json());
                }
            }
            // Wallpaper sources, Wallpaper Engine and live wallpapers.
            "wallpaper" => self.on_wallpaper_ipc(client, message),
            // Desktop widgets: what's on the screens, and everything done to it.
            "widgets" => {
                let (ipc, re) = (self.ipc.clone(), message.get("re").cloned().unwrap_or(Value::Null));
                // Always answered.
                let reply = move |v: Value| {
                    if let Some(ipc) = ipc {
                        ipc.send(client, &json!({ "type": "widgets", "answer": v, "re": re }));
                    }
                };
                match text("do").as_str() {
                    "edit" => self.edit_widgets(),
                    "curtain" => self.desk.curtain(message.get("on").and_then(Value::as_bool)),
                    "panel" => self.widgets_panel(),
                    // Asked by a widget itself: nobody else on the channel may.
                    "open" if client == 0 => self.widget_opens(&text("what"), text("to").trim()),
                    // From before there was one list: everything finds its
                    // place again. Spots for one wallpaper only are no more.
                    "reset_layouts" => return self.desk.ask(crate::desk::Ask::Do { screen: None, what: nightsky_widgets::edit::Do::Arrange }, reply),
                    "clear_pins" => {}
                    "fonts" => {
                        let dir = crate::desk::host::fonts_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        self.work.send(super::work::Job::Open { target: dir.display().to_string(), args: None, said: super::work::Said::default() });
                    }
                    other => {
                        if let Some(ask) = crate::desk::Ask::of(message) {
                            return self.desk.ask(ask, reply);
                        }
                        log::info(format!("widgets: nothing called \"{other}\", or not like that"));
                        return reply(json!({ "ok": false, "error": "That isn't something widgets can do" }));
                    }
                }
                reply(json!({ "ok": true }));
            }
            // The right-click menu, for Settings: `{"op": "menu", "do": "pictures" | "try"}`.
            "menu" => {
                let ipc = self.ipc.clone();
                let reply: crate::wallpaper::Reply = Box::new(move |v: Value| {
                    if let Some(ipc) = ipc {
                        ipc.send(client, &json!({ "type": "menu", "answer": v }));
                    }
                });
                self.on_menu_ipc(&text("do"), message, reply);
            }
            // Project Night Sky's lock screen: `{"op": "lock", "do": "status" | "try" | "look"}`.
            "lock" => {
                let ipc = self.ipc.clone();
                let reply: crate::wallpaper::Reply = Box::new(move |v: Value| {
                    if let Some(ipc) = ipc {
                        ipc.send(client, &json!({ "type": "lock", "answer": v }));
                    }
                });
                match text("do").as_str() {
                    _ if !crate::lock::runs() => reply(json!({ "ok": false, "error": "the lock screen isn't running in Project Night Sky" })),
                    "status" => crate::lock::tell(crate::lock::Tell::Status(reply)),
                    "try" => crate::lock::tell(crate::lock::Tell::Try(Some(text("design")), reply)),
                    // Set up or taken off just now.
                    "look" => {
                        crate::lock::tell(crate::lock::Tell::SetUp);
                        reply(json!({ "ok": true }));
                    }
                    other => reply(json!({ "ok": false, "error": format!("nothing called \"{other}\"") })),
                }
            }
            // Your own cutout of the wallpaper's subject: chosen or forgotten
            // for a picture, a screen's, or every screen's.
            "cutout" => {
                use crate::desk::cutout::{self, Target};
                let target = match (text("picture"), text("screen")) {
                    (p, _) if !p.is_empty() => Target::Picture(p),
                    (_, s) if !s.is_empty() => Target::Screen(s),
                    _ => Target::Shown,
                };
                match text("do").as_str() {
                    "choose" if !text("path").is_empty() => cutout::ask(target, Some(std::path::PathBuf::from(text("path")))),
                    "forget" => cutout::ask(target, None),
                    other => log::info(format!("cutout: nothing called \"{other}\" (choose needs a path)")),
                }
            }
            // The live wallpaper host.
            "live_note" => self.on_live_note(message),
            // A live activity, from anything on the channel.
            "activity" => self.on_activity_ipc(kind, message),
            // The virtual desktops, for Settings: each one's name, windows and apps.
            "desktops" => {
                let d = self.desktops_now();
                let list: Vec<Value> = d.list.iter().enumerate().map(|(i, x)| json!({ "id": format!("{:032x}", x.id.to_u128()), "name": x.title(i), "named": !x.name.trim().is_empty(), "windows": x.windows, "apps": x.apps })).collect();
                if let Some(ipc) = &self.ipc {
                    ipc.send(client, &json!({ "type": "desktops", "list": list, "current": d.current, "full": d.full }));
                }
            }
            // Something done to them: new, close, rename, reorder, go, wallpaper.
            "desktop" => {
                use nightsky_win::desktops::{Ask, Which};
                // Which one: by its "id" (as "desktops" gives it), else by its "index";
                // neither, and nothing is done to any.
                let which = match (message.get("id").and_then(Value::as_str).and_then(|x| u128::from_str_radix(x, 16).ok()), message.get("index").and_then(Value::as_u64)) {
                    (Some(id), _) => Some(Which::Id(windows::core::GUID::from_u128(id))),
                    (None, Some(i)) => Some(Which::At(i as usize)),
                    (None, None) => None,
                };
                let to = message.get("to").and_then(Value::as_u64);
                let ask = match (text("do").as_str(), which) {
                    ("new", _) => Some(Ask::New { name: Some(text("name")), go: message.get("go").and_then(Value::as_bool).unwrap_or(false) }),
                    ("close", Some(w)) => Some(Ask::Close(w)),
                    ("rename", Some(w)) => Some(Ask::Rename(w, text("name"))),
                    ("reorder", Some(w)) => to.map(|to| Ask::Reorder(w, to as usize)),
                    ("go", Some(w)) => Some(Ask::Go(w)),
                    ("wallpaper", Some(w)) => Some(Ask::Wallpaper(w, text("path"))),
                    _ => None,
                };
                if let Some(ask) = ask {
                    self.ask_desktops(ask);
                }
            }
            // `nightsky tray`: every icon the dock's tray holds, and how its app is told of clicks.
            "tray" => {
                let icons: Vec<Value> = nightsky_win::tray::report()
                    .into_iter()
                    .map(|(owner, id, tip, callback, version, hidden, picture)| {
                        serde_json::json!({
                            "app": nightsky_win::focus::path_of_window(owner).unwrap_or_default(),
                            "window": format!("{owner:#x}"),
                            "id": id,
                            "tip": tip,
                            "callback": callback,
                            "version": version,
                            "hidden": hidden,
                            "picture": picture,
                            "alive": nightsky_win::window::exists(owner),
                        })
                    })
                    .collect();
                if let Some(ipc) = &self.ipc {
                    ipc.send(client, &serde_json::json!({ "type": "tray", "icons": icons }));
                }
            }
            // What the dial was used for (`nightsky usage`, Settings' Most used).
            "usage" => {
                if let Some(ipc) = &self.ipc {
                    ipc.send(client, &self.tally.usage.report(message.get("top").and_then(Value::as_u64).unwrap_or(30) as usize));
                }
            }
            "usage_clear" => {
                self.tally.usage.clear();
                log::info("usage counts cleared");
                if let Some(ipc) = &self.ipc {
                    ipc.send(client, &self.tally.usage.report(30));
                }
            }
            "reload" => self.reload(),

            "reload_data" => self.reload_data(),
            // A dial event without the dial: `nightsky press` / `nightsky turn`, and tests.
            "simulate" => {
                let control = nightsky_protocol::Control::from_key(&text("control"));
                match control {
                    Some(c) => {
                        let pressed = message.get("pressed").and_then(Value::as_bool).unwrap_or(true);
                        let now = self.now();
                        let hand = match text("hand").as_str() {
                            "mouse" => nightsky_engine::Hand::Mouse,
                            "keyboard" => nightsky_engine::Hand::Keyboard,
                            _ => nightsky_engine::Hand::Dial,
                        };
                        self.on_hand(hand, c, pressed, now);
                        // As after a real press: holds and repeats need their timer.
                        self.schedule_tick();
                    }
                    None => log::warn(format!("{kind} simulated an unknown control: {}", text("control"))),
                }
            }
            // What the wheel's window reports, for tests.
            "wheel_pointer" => {
                if let Some(what) = crate::island::WheelPointer::read(message.get("what").and_then(Value::as_u64).unwrap_or(9) as usize, message.get("far").and_then(Value::as_i64).unwrap_or(0) as isize) {
                    self.on_wheel_pointer(what);
                }
            }
            "quit" => {
                log::info(format!("{kind} asked Project Night Sky to stop"));
                // SAFETY: closes our own window; the loop then hands the dial back.
                let _ = unsafe { PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
            // Project Night Sky's own Start: `{"type": "start", "do": "open" | "toggle" | "close"}`.
            "start" => match text("do").as_str() {
                "close" => self.close_start(),
                what => self.start(crate::island::StartSource::Asked, None, what == "toggle"),
            },
            "pause" => self.pause(),
            // Glass: `{"op": "glass", "do": "kill" | "revive" | "allow", "app": path}`.
            "glass" => match text("do").as_str() {
                "kill" => self.glass.kill(),
                "revive" => self.glass.revive(),
                "allow" => self.glass.allow(text("app")),
                _ => {}
            },
            "resume" => self.resume(),
            "panel" => self.island.show(Show::Dock(crate::island::DockShow::Check(text("do") == "nightsky"))),
            "timer" => {
                self.actions.timer_draft = Some(message.get("minutes").and_then(Value::as_i64).unwrap_or(0).clamp(0, MOST_TIMER_MINUTES as i64) as i32);
                self.start_focus_timer();
            }
            "switcher" => {
                let op = match text("do").as_str() {
                    "open" => Some(SwitchOp::Open),
                    "next" => Some(SwitchOp::Next),
                    "previous" => Some(SwitchOp::Previous),
                    "pick" => Some(SwitchOp::Pick),
                    "cancel" => Some(SwitchOp::Cancel),
                    _ => None,
                };
                if let Some(op) = op {
                    self.switch_op(op);
                }
            }
            "theme_try" => self.try_theme(&text("json")),
            "theme_try_end" => self.end_try(),
            "look" => self.on_look_ipc(message),
            "edit_mode" => self.edit_mode = message.get("on").and_then(Value::as_bool).unwrap_or(false),
            "run" => match Action::parse(&text("action")) {
                Ok(action) => {
                    let effects = vec![Effect::Run(action)];
                    self.apply(effects);
                }
                Err(e) => log::warn(format!("{kind} asked to run a bad action: {e}")),
            },
            // A short status line, from a mod (checked there: label, icon, tone).
            "chip" if kind.starts_with("mod:") => {
                let tone = match text("tone").as_str() {
                    "good" => Tone::Good,
                    "warn" => Tone::Warm,
                    "alert" => Tone::Alert,
                    _ => Tone::Plain,
                };
                self.island.show(Show::Chip { icon: text("icon"), label: text("label"), tone });
            }
            "mod_window" if kind.starts_with("mod:") => self.mod_window(kind, message),
            "mod_glass" if kind.starts_with("mod:") => self.mod_glass(kind, message),
            "mods_listen" if kind == "mod:" => self.mods_listen(message.get("bits").and_then(Value::as_u64).unwrap_or(0) as u32),
            // Each mod running, stopped or busy, for Settings' Mods page.
            "mods_status" => {
                if let Some(ipc) = &self.ipc {
                    let mut status = self.mods.status();
                    status["type"] = json!("mods_status");
                    // Which of Project Night Sky's own features Windhawk's mods hold off now.
                    status["windhawk"] = super::windhawk_hold::status();
                    ipc.send(client, &status);
                }
            }
            // Start again, for a mod its errors stopped.
            "mod_restart" => self.mods.restart(&text("id")),
            "notify" => {
                let title = text("title");
                let body = text("text");
                log::info(format!("notice from {kind}: {title} {body}"));
                let (title, body) = if title.is_empty() { (body, String::new()) } else { (title, body) };
                self.island.show(Show::Notice { icon: "notification".into(), title, text: body });
            }
            // Opens or scrolls the dashboard without the pointer (`nightsky dashboard`, checks).
            "dashboard" => self.island.show(Show::Dashboard {
                open: message.get("open").and_then(Value::as_bool),
                scroll: message.get("scroll").and_then(Value::as_i64).unwrap_or(0) as i32,
            }),
            "context" => self.on_context(kind, message),
            "autostart" => {
                autostart::set(message.get("on").and_then(Value::as_bool).unwrap_or(false));
                self.update_tip();
            }
            _ => log::warn(format!("{kind} sent an unknown message: {op}")),
        }
    }

    /// What an app reports about itself: the browser's page.
    fn on_context(&mut self, kind: &str, message: &Value) {
        match kind {
            k if k.starts_with("browser") && (message.get("downloads").is_some() || message.get("download_done").is_some()) => self.on_downloads(message),
            k if k.starts_with("browser") => {
                // What a video command did (1.5×, 12:04, Captions on), on the island.
                if let Some(notice) = message.get("notice").and_then(Value::as_str) {
                    self.island.show(Show::Did { icon: "check".into(), label: notice.to_string() });
                }
                if let Some(page) = message.get("page") {
                    self.on_page_state(page);
                }
                let Some(url) = message.get("url").and_then(Value::as_str) else { return };
                self.focus.browser_url = url.to_string();
                if self.engine.is_browser(&self.focus.front.exe) {
                    // Re-match with the new address (a different site may want a different profile).
                    self.update_focus(true);
                }
            }
            _ => {}
        }
    }
}

impl App {
    /// What the page in front says of itself, through the browser bridge:
    /// views on (theater, mini player, captions), an ad, Shorts, a live stream,
    /// the speed. It marks the wheels and shows the speed while it's turned.
    fn on_page_state(&mut self, page: &Value) {
        let views: Vec<String> = page.get("views").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
        let live = page.get("live").and_then(Value::as_bool).unwrap_or(false);
        let changed = views != self.focus.page_views || live != self.focus.page_live;
        self.focus.page_views = views;
        self.focus.page_live = live;
        if let Some(speed) = page.get("speed").and_then(Value::as_f64) {
            if let Some((label, icon)) = self.engine.adjusting().filter(|(_, icon)| *icon == "speed").map(|(l, i)| (l.to_string(), i.to_string())) {
                let value = Some(format!("{}×", (speed * 100.0).round() / 100.0));
                if value != self.actions.adjust_value {
                    self.actions.adjust_value = value;
                    self.island.show(Show::Adjust { icon, label, value: self.actions.adjust_value.clone(), detail: self.actions.adjust_detail.clone() });
                }
            }
        }
        if changed && self.engine.is_browser(&self.focus.front.exe) {
            self.update_focus(true);
        }
    }
}

/// The shell path, for `nightsky status`: whether the DLL is attached and in
/// which mode, when explorer last sent Start's press, what it took from
/// explorer (and what it looked for and didn't find), and why it isn't
/// attached if it isn't.
fn shell_json(s: &nightsky_win::shell_start::Status) -> Value {
    json!({
        "attached": s.attached,
        "state": s.state,
        "mode": s.mode,
        "explorer_pid": Some(s.explorer_pid).filter(|p| *p != 0),
        "last_tasklist_ago_ms": s.last_tasklist_ms,
        "tasklist": { "seen": s.tasklist.0, "taken": s.tasklist.1, "passed_stuck": s.tasklist.2 },
        "removed": s.removed,
        "refused": s.refused,
        "missing": s.missing,
        "remade": s.remade,
        "restore_failed": s.restore_failed,
        "own_hotkeys": s.own,
        "own_failed": s.own_failed,
        "error": s.error,
    })
}

/// Memory only Project Night Sky uses (private bytes), for diagnostics.
pub(super) fn private_kb() -> Option<usize> {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    // SAFETY: fills a struct of the size we pass, for our own process.
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters as *mut _ as *mut PROCESS_MEMORY_COUNTERS, counters.cb) }.ok()?;
    Some(counters.PrivateUsage / 1024)
}

/// What the heap holds: [in use, kept for later], for diagnostics. Far apart,
/// memory was let go in pieces too small to give back to Windows.
fn heap_kb() -> Option<[usize; 2]> {
    use windows::Win32::System::Memory::{GetProcessHeap, HEAP_SUMMARY, HeapSummary};
    let mut s = HEAP_SUMMARY { cb: size_of::<HEAP_SUMMARY>() as u32, ..Default::default() };
    // SAFETY: fills a struct of the size we pass, for our own heap.
    unsafe { HeapSummary(GetProcessHeap().ok()?, 0, &mut s) }.as_bool().then_some(())?;
    Some([s.cbAllocated / 1024, (s.cbCommitted - s.cbAllocated.min(s.cbCommitted)) / 1024])
}

/// Profile file name of a control, as the settings app knows it.
pub(super) fn control_name(control: nightsky_protocol::Control) -> &'static str {
    use nightsky_protocol::Control as C;
    match control {
        C::TopLeft => "top_left",
        C::TopMiddle => "top_middle",
        C::TopRight => "top_right",
        C::SideLeftUpper => "side_left_upper",
        C::SideRightUpper => "side_right_upper",
        C::SideLeftLower => "side_left_lower",
        C::SideRightLower => "side_right_lower",
        C::KnobPress => "knob_click",
        C::KnobLeft | C::KnobRight => "knob_turn",
        C::KnobPressLeft | C::KnobPressRight => "knob_press_turn",
        C::Unknown(_) => "unknown",
    }
}
