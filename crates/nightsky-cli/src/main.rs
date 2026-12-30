//! `nightsky`: Project Night Sky's command line tool. It talks to the background app, starts
//! it, sets up what the installer needs, and can check a real dial directly with
//! the protocol core while the background app is stopped.

mod keys;
mod lock;
mod setup;

use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use nightsky_device::{Dial, DialEvent, Error};
use nightsky_protocol::{Command, Control, Message};
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::core::BOOL;

const USAGE: &str = "\
usage: nightsky [command]

Project Night Sky
  start                start the Project Night Sky background app
  status               state of the running background app
  tray                 the icons in the dock's tray, and how each app hears clicks
  usage [n] | usage clear
                       what the dial is used for, the most used first (counted on
                       this PC only, in usage.json), or forget the counts
  pause | resume       pause Project Night Sky (the dial uses its own keys) or resume it
  quit                 stop the background app (it hands the dial back)
  notify <title> [text]  show a notice on screen
  activity set|end|remove <id> [--title T] [--detail D] [--progress P] [--value V] [--app EXE]
                       [--phase running|paused|needs_you] [--kind K] [--seconds-left S] [--quiet]
                       a live activity on the island, from any script
  track -- <command>   run a command with it on the island until it ends
  audio check          whether each sound output really opens a stream, and why not
  audio repair         the same, and fixes an output with a stale sound mixer format
  audio test           plays a short, soft tone on the default output, as an app would
  media                list apps in Windows media controls (what Project Night Sky can play and pause)
  widgets edit         open the widget editor on the desktop (Esc leaves it)
  widgets curtain [on|off]  the privacy curtain over the widgets: toggles, or sets it
  widgets reset        Project Night Sky finds every widget its place afresh

Setup
  setup                make the task that starts Project Night Sky (the installer runs this)
  setup remove         undo setup
  close                close Project Night Sky, however stuck, and give Windows its own
                       taskbar, Start and Alt+Tab back
  restore              bring back the taskbar if a forced stop left it hidden
  keys install         keep Alt+Tab and the volume keys Project Night Sky's own over administrator
                       windows (asks for admin rights once)
  keys remove          undo keys install
  keys status          off, on, stopped, or update
  lock install         set up Project Night Sky's lock screen (asks for admin rights once); turn it on
                       in Settings, Look, Lock screen
  lock remove          undo lock install
  lock status          off, on, stopped, other (another account's), or update
  native-host install  let Zen, Firefox, Chrome, Edge, Brave, Vivaldi and Opera start the
                       browser bridge
  native-host uninstall  undo native-host install
  hook <claude|codex>  for Claude Code or Codex hooks: reads the event on stdin, shows a notice

Checks without the dial (Project Night Sky must be running)
  press <key> [ms]     act as if a dial key was pressed (top_left, top_middle, top_right,
                       side_left_upper, side_left_lower, side_right_upper,
                       side_right_lower, knob_click)
  turn <left|right> [n] [press]   act as if the knob turned n notches (press: while pressed)
  switcher <what>      window switcher: open, next, previous, pick, cancel
  panel <nightsky|close>  open Project Night Sky's menu on the dock, or close any panel
  dashboard <open|close|scroll <n>>  open the dashboard without the pointer, move n panes
  timer <minutes>      start the focus timer, up to 240; 0 stops it
  run <action>         run one action as a key would, e.g. run keys:escape
  trace                show each press and what Project Night Sky did with it, until Ctrl+C

Talking to the dial itself (stop Project Night Sky first with nightsky quit)
  monitor              show live key and knob events (default); Ctrl+C hands the dial back
  info                 firmware version, battery, sleep time, knob click strength
  strength <0-255>     set the knob's click strength
  handback             return the dial to its stored shortcuts
  vibrate <time> <0-255>  experimental: send vibration parameters";

static STOP: AtomicBool = AtomicBool::new(false);

const BESIDE_NIGHTSKY: &str = "Project Night Sky is running and holds the dial. Stop it first with `nightsky quit`, or use `nightsky status`";

/// Whether this command opens its own session with the dial. Beside a live
/// one that would hand the dial back when it ended, and the background app
/// would go on thinking it's connected.
fn opens_a_session(args: &[&str]) -> bool {
    matches!(args, [] | ["monitor" | "info" | "handback"] | ["strength", _] | ["vibrate", _, _])
}

unsafe extern "system" fn on_ctrl(_kind: u32) -> BOOL {
    STOP.store(true, Ordering::Release);
    1
}

fn main() -> ExitCode {
    // SAFETY: registers a handler that only sets an atomic flag.
    unsafe { SetConsoleCtrlHandler(Some(on_ctrl), 1) };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if opens_a_session(&args) && nightsky_ipc::Client::connect("cli").is_ok() {
        eprintln!("nightsky: {BESIDE_NIGHTSKY}");
        return ExitCode::FAILURE;
    }
    let result = match args.as_slice() {
        [] | ["monitor"] => monitor(),
        ["info"] => info(),
        ["strength", v] => match v.parse() {
            Ok(v) => one_shot(Command::SetMotorStrength(v)),
            Err(_) => usage(),
        },
        ["vibrate", t, i] => match (t.parse(), i.parse()) {
            (Ok(time), Ok(intensity)) => one_shot(Command::SetVibration { time, intensity }),
            _ => usage(),
        },
        ["handback"] => handback(),
        // Run as administrator by the taskbar, to close a window that refuses it.
        ["close-window", windows @ ..] => {
            let windows: Vec<isize> = windows.iter().filter_map(|h| h.parse().ok()).collect();
            for hwnd in &windows {
                nightsky_win::window::close(*hwnd);
            }
            if !nightsky_win::window::gone(&windows) {
                return ExitCode::FAILURE;
            }
            Ok(())
        }
        ["keys", "status"] => {
            println!("{}", keys::status());
            Ok(())
        }
        ["keys", "refresh"] => {
            if let Err(why) = keys::refresh() {
                eprintln!("nightsky: {why}");
                return ExitCode::FAILURE;
            }
            Ok(())
        }
        ["lock", "status"] => {
            println!("{}", lock::status());
            Ok(())
        }
        ["lock", "install-now", user] => return lock::exit_code(lock::install_now(user)),
        ["lock", "remove-now"] => return lock::exit_code(lock::remove_now()),
        ["lock", step @ ("install" | "remove" | "refresh")] => {
            let done = match *step {
                "install" => lock::install(),
                "refresh" => lock::refresh(),
                _ => lock::remove(),
            };
            // The background app prepares what it shows; if it isn't running
            // it finds out when it starts.
            if let Ok(mut client) = nightsky_ipc::Client::connect("cli") {
                let _ = client.send(&serde_json::json!({ "op": "lock", "do": "look" }));
            }
            if let Err(why) = done {
                eprintln!("nightsky: {why}");
                return ExitCode::FAILURE;
            }
            Ok(())
        }
        ["start"] => return setup::start(),
        ["setup"] => return setup::install(),
        ["setup", "remove"] => return setup::remove(),
        ["restore"] => return setup::restore(),
        ["close"] => return setup::close(),
        ["setup", "forget"] => {
            nightsky_win::credential::delete(nightsky_win::credential::OBS);
            Ok(())
        }
        ["keys", "install-now"] => return keys::exit_code(keys::install_now()),
        ["keys", "remove-now"] => return keys::exit_code(keys::remove_now()),
        ["keys", step @ ("install" | "remove")] => {
            let done = match *step {
                "install" => keys::elevate("install-now"),
                _ if !keys::installed() => Ok(()),
                _ => keys::elevate("remove-now"),
            };
            if let Err(why) = done {
                eprintln!("nightsky: {why}");
                return ExitCode::FAILURE;
            }
            Ok(())
        }
        ["audio", "check"] => return audio_check(false),
        ["audio", "repair"] => return audio_check(true),
        ["audio", "test"] => return audio_test(),
        ["pause"] => send(serde_json::json!({ "op": "pause" })),
        ["resume"] => send(serde_json::json!({ "op": "resume" })),
        ["media"] => media(),
        ["status"] => status(),
        ["tray"] => ask_app("tray"),
        ["usage"] => used(30),
        ["usage", "clear"] => clear_usage(),
        ["usage", n] => used(n.parse().unwrap_or(30)),
        ["notify", title] => notify(title, ""),
        ["notify", title, text] => notify(title, text),
        ["hook", agent] => hook(agent),
        ["activity", rest @ ..] => activity(rest),
        ["track", rest @ ..] => track(rest),
        ["native-host", "install"] => native_install(true),
        ["native-host", "uninstall"] => native_install(false),
        ["quit"] => send(serde_json::json!({ "op": "quit" })),
        ["press", key] => press(key, 80),
        ["press", key, ms] => press(key, ms.parse().unwrap_or(80)),
        ["turn", way] => turn(way, 1, false),
        ["turn", way, n] => turn(way, n.parse().unwrap_or(1), false),
        ["turn", way, n, "press"] => turn(way, n.parse().unwrap_or(1), true),
        ["dashboard", "open"] => send(serde_json::json!({ "op": "dashboard", "open": true })),
        ["dashboard", "close"] => send(serde_json::json!({ "op": "dashboard", "open": false })),
        ["dashboard", "scroll", n] => send(serde_json::json!({ "op": "dashboard", "scroll": n.parse::<i32>().unwrap_or(1) })),
        ["run", action] => send(serde_json::json!({ "op": "run", "action": action })),
        ["switcher", what] => send(serde_json::json!({ "op": "switcher", "do": what })),
        ["panel", what] => send(serde_json::json!({ "op": "panel", "do": what })),
        ["timer", minutes] => send(serde_json::json!({ "op": "timer", "minutes": minutes.parse::<u32>().unwrap_or(0) })),
        ["trace"] => trace(),
        ["widgets", "edit"] => send(serde_json::json!({ "op": "widgets", "do": "edit" })),
        ["widgets", "curtain"] => send(serde_json::json!({ "op": "widgets", "do": "curtain" })),
        ["widgets", "curtain", on @ ("on" | "off")] => send(serde_json::json!({ "op": "widgets", "do": "curtain", "on": *on == "on" })),
        ["widgets", "reset"] => send(serde_json::json!({ "op": "widgets", "do": "reset_layouts" })),
        // Started by a browser: Chrome passes the extension origin, Firefox the manifest path.
        ["native-host", ..] => native_host(),
        [first, ..] if first.starts_with("chrome-extension://") || first.ends_with(".json") => native_host(),
        _ => usage(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("nightsky: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> Result<(), Error> {
    println!("{USAGE}");
    Ok(())
}

fn now() -> String {
    // SAFETY: fills a stack struct.
    let t = unsafe {
        let mut t: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!("{:02}:{:02}:{:02}.{:03}", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

/// Connects, retrying once a second while the dial is asleep or off.
fn connect_waiting() -> Result<Option<Dial>, Error> {
    let mut told = false;
    while !STOP.load(Ordering::Acquire) {
        match Dial::connect() {
            Ok(dial) => return Ok(Some(dial)),
            Err(Error::NotFound) => {
                if !told {
                    println!("{}  waiting for the dial: press any key on it to wake it", now());
                    told = true;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

fn describe(message: &Message) -> String {
    match message {
        Message::Input { control, .. } if control.is_rotation() => control.name().to_string(),
        Message::Input { control, pressed } => format!("{} {}", control.name(), if *pressed { "down" } else { "up" }),
        Message::Battery { millivolts, percent: Some(p) } => format!("battery {p}% ({millivolts} mV)"),
        Message::Battery { millivolts, percent: None } => format!("battery {millivolts} mV"),
        Message::Charging(on) => format!("charging: {on}"),
        Message::Nap(on) => format!("nap: {on}"),
        Message::Version { major, minor, patch } => format!("firmware {major}.{minor}.{patch}"),
        Message::SleepTime { seconds } => format!("sleeps after {seconds} s idle"),
        Message::MotorStrength(v) => format!("knob click strength {v}"),
        Message::Vibration { time, intensity } => format!("vibration params time={time} intensity={intensity}"),
        Message::HeartbeatAck { online } => format!("heartbeat ack (online: {online})"),
        Message::UnlockReply { .. } => "handshake reply".into(),
        Message::Other(p) => format!("other {}", p.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")),
    }
}

fn monitor() -> Result<(), Error> {
    let mut notches: i64 = 0;
    while let Some(mut dial) = connect_waiting()? {
        println!("{}  connected (genuine dial). Ctrl+C hands it back.", now());
        loop {
            if STOP.load(Ordering::Acquire) {
                dial.hand_back()?;
                println!("{}  handed back: the dial's own shortcuts work again", now());
                return Ok(());
            }
            match dial.recv_timeout(Duration::from_millis(100)) {
                None | Some(DialEvent::Message(Message::HeartbeatAck { .. }) | DialEvent::HeartbeatFailed(_) | DialEvent::WriteFailed(_)) => {}
                Some(DialEvent::Message(m @ Message::Input { control, .. })) if control.is_rotation() => {
                    notches += if matches!(control, Control::KnobLeft | Control::KnobPressLeft) { -1 } else { 1 };
                    println!("{}  {:<22} position {notches:+}", now(), describe(&m));
                }
                Some(DialEvent::Message(m)) => println!("{}  {}", now(), describe(&m)),
                Some(DialEvent::Disconnected) => {
                    println!("{}  dial disconnected (asleep or off)", now());
                    break;
                }
            }
        }
    }
    Ok(())
}

/// Collects replies for a short while after sending some commands.
fn ask(dial: &mut Dial, commands: &[Command]) -> Result<(), Error> {
    for command in commands {
        dial.send(*command)?;
    }
    let until = Instant::now() + Duration::from_millis(400 + 150 * commands.len() as u64);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match dial.recv_timeout(left) {
            Some(DialEvent::Message(Message::HeartbeatAck { .. } | Message::Input { .. }) | DialEvent::HeartbeatFailed(_) | DialEvent::WriteFailed(_)) | None => {}
            Some(DialEvent::Message(m)) => println!("  {}", describe(&m)),
            Some(DialEvent::Disconnected) => break,
        }
    }
    Ok(())
}

fn info() -> Result<(), Error> {
    let Some(mut dial) = connect_waiting()? else { return Ok(()) };
    println!("dial connected (genuine)");
    ask(&mut dial, &[Command::GetVersion, Command::GetBattery, Command::GetSleepTime, Command::GetMotorStrength, Command::GetVibration])
}

fn one_shot(command: Command) -> Result<(), Error> {
    let Some(mut dial) = connect_waiting()? else { return Ok(()) };
    ask(&mut dial, &[command])
}

fn media() -> Result<(), Error> {
    match nightsky_win::media::Media::new() {
        Ok(media) => {
            let sessions = media.list();
            if sessions.is_empty() {
                println!("no app is in Windows media controls right now");
            }
            for (id, playing, current) in sessions {
                println!("{:<9} {}{id}", if playing { "playing" } else { "paused" }, if current { "* " } else { "  " });
            }
            for exe in ["zen.exe", "firefox.exe", "chrome.exe", "msedge.exe", "app.exe"] {
                for (_, title, id) in nightsky_win::focus::windows_of(exe) {
                    println!("window {exe:<11} id {:<22} {title}", id.unwrap_or_else(|| "(none)".into()));
                }
            }
        }
        Err(e) => println!("media controls unavailable: {e}"),
    }
    if let Ok(audio) = nightsky_win::audio::Audio::new() {
        for sound in audio.app_sounds().unwrap_or_default() {
            println!("sound {:<8} {}", if sound.playing { "running" } else { "stopped" }, sound.exe);
        }
    }
    Ok(())
}

fn handback() -> Result<(), Error> {
    let Some(mut dial) = connect_waiting()? else { return Ok(()) };
    dial.hand_back()?;
    println!("handed back: the dial's own shortcuts work again");
    Ok(())
}

fn connect() -> Result<nightsky_ipc::Client, Error> {
    nightsky_ipc::Client::connect("cli").map_err(|_| Error::Io(std::io::Error::other("Project Night Sky is not running")))
}

fn send(message: serde_json::Value) -> Result<(), Error> {
    connect()?.send(&message)?;
    Ok(())
}

/// A dial key pressed for `ms` milliseconds, without the dial.
fn press(key: &str, ms: u64) -> Result<(), Error> {
    let mut client = connect()?;
    client.send(&serde_json::json!({ "op": "simulate", "control": key, "pressed": true }))?;
    std::thread::sleep(Duration::from_millis(ms));
    client.send(&serde_json::json!({ "op": "simulate", "control": key, "pressed": false }))?;
    std::thread::sleep(Duration::from_millis(30));
    Ok(())
}

/// Knob notches, slow enough not to accelerate.
fn turn(way: &str, notches: u32, pressed: bool) -> Result<(), Error> {
    let control = match (way, pressed) {
        ("left", false) => "knob_left",
        ("right", false) => "knob_right",
        ("left", true) => "knob_press_left",
        ("right", true) => "knob_press_right",
        _ => return usage(),
    };
    let mut client = connect()?;
    for _ in 0..notches {
        client.send(&serde_json::json!({ "op": "simulate", "control": control, "pressed": true }))?;
        std::thread::sleep(Duration::from_millis(110));
    }
    Ok(())
}

/// Prints what Project Night Sky does with each press, until Ctrl+C.
fn trace() -> Result<(), Error> {
    let mut client = connect()?;
    client.send(&serde_json::json!({ "op": "subscribe", "topics": ["input", "trace"] }))?;
    std::thread::spawn(move || {
        while let Ok(Some(m)) = client.recv() {
            let time = now();
            match m.get("type").and_then(|t| t.as_str()) {
                Some("input") => println!("{time}  {} {}", m["control"].as_str().unwrap_or("?"), if m["pressed"] == true { "down" } else { "up" }),
                _ => println!("{time}    [{}] {}", m["profile"].as_str().unwrap_or(""), m["text"].as_str().unwrap_or("")),
            }
        }
    });
    while !STOP.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Asks the background app one thing and prints its answer.
fn ask_app(op: &str) -> Result<(), Error> {
    let mut client = connect()?;
    client.send(&serde_json::json!({ "op": op }))?;
    if let Some(reply) = client.recv()? {
        println!("{}", serde_json::to_string_pretty(&reply).unwrap_or_default());
    }
    Ok(())
}

/// The most used first, one a line: how many times, then where and what.
fn used(top: u64) -> Result<(), Error> {
    let mut client = connect()?;
    client.send(&serde_json::json!({ "op": "usage", "top": top }))?;
    let Some(reply) = client.recv()? else { return Ok(()) };
    if reply.get("on").and_then(serde_json::Value::as_bool) == Some(false) {
        println!("Counting is off (Settings > Wheels > How they behave).");
        return Ok(());
    }
    let days = reply.get("days").and_then(serde_json::Value::as_u64).unwrap_or(0);
    let since = reply.get("since").and_then(serde_json::Value::as_str).unwrap_or("today");
    println!("Over {days} day{} since {since}:", if days == 1 { "" } else { "s" });
    for t in reply.get("top").and_then(serde_json::Value::as_array).into_iter().flatten() {
        let count = t.get("count").and_then(serde_json::Value::as_u64).unwrap_or(0);
        let what = t.get("what").and_then(serde_json::Value::as_str).unwrap_or_default();
        println!("{count:>6}  {what}");
    }
    Ok(())
}

fn clear_usage() -> Result<(), Error> {
    let mut client = connect()?;
    client.send(&serde_json::json!({ "op": "usage_clear" }))?;
    client.recv()?;
    println!("Usage counts cleared.");
    Ok(())
}

fn status() -> Result<(), Error> {

    let mut client = connect()?;
    client.send(&serde_json::json!({ "op": "status" }))?;
    if let Some(reply) = client.recv()? {
        println!("{}", serde_json::to_string_pretty(&reply).unwrap_or_default());
    }
    Ok(())
}

fn notify(title: &str, text: &str) -> Result<(), Error> {
    if let Ok(mut client) = nightsky_ipc::Client::connect("cli") {
        client.send(&serde_json::json!({ "op": "notify", "title": title, "text": text }))?;
    }
    Ok(())
}

/// Claude Code and Codex hooks: never block or fail the agent, whatever
/// happens here. Each session is a live activity on the island: working (with
/// what it's doing and for how long), waiting on you (with its question), then
/// done or failed.
fn hook(agent: &str) -> Result<(), Error> {
    use std::io::Read;
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let event: serde_json::Value = serde_json::from_str(&input).unwrap_or_default();
    if let Some(message) = hook_activity(agent, &event) {
        if let Ok(mut client) = nightsky_ipc::Client::connect("hook") {
            let _ = client.send(&message);
        }
    }
    Ok(())
}

/// What a hook event says about its session, as an activity message.
fn hook_activity(agent: &str, event: &serde_json::Value) -> Option<serde_json::Value> {
    use serde_json::json;
    let text = |key: &str| event.get(key).and_then(|v| v.as_str()).unwrap_or_default();
    let name = match agent {
        "claude" => "Claude Code",
        "codex" => "Codex",
        other => other,
    };
    let project = text("cwd").rsplit(['\\', '/']).find(|s| !s.is_empty()).unwrap_or_default().to_string();
    let session = if text("session_id").is_empty() { project.clone() } else { text("session_id").to_string() };
    let id = format!("{agent}:{session}");
    let title = if project.is_empty() { name.to_string() } else { format!("{name} · {project}") };
    let set = |detail: &str, phase: &str| json!({ "op": "activity", "do": "set", "id": id, "kind": "session", "title": title, "detail": detail, "phase": phase, "icon": "code", "actions": [{ "label": "Put away", "icon": "close", "name": "hide" }] });
    Some(match text("hook_event_name") {
        "UserPromptSubmit" => {
            let mut m = set("Working", "running");
            m["seconds_in"] = json!(0);
            m
        }
        "PreToolUse" => set(&doing(text("tool_name"), event.get("tool_input")), "running"),
        "PostToolUse" => set("Working", "running"),
        "PostToolUseFailure" => set("A step hit an error, still working", "running"),
        "Notification" | "PermissionRequest" => {
            let question = event.get("message").and_then(|v| v.as_str()).unwrap_or("Needs you");
            // The reminder that a finished session has sat a minute isn't a question:
            // the session already said it was done.
            let idle = text("notification_type") == "idle_prompt" || question.to_ascii_lowercase().contains("waiting for your input");
            if idle {
                return None;
            }
            set(&question.chars().take(90).collect::<String>(), "needs_you")
        }
        "Stop" => json!({ "op": "activity", "do": "end", "id": id, "detail": "Done" }),
        "StopFailure" => json!({ "op": "activity", "do": "end", "id": id, "ok": false, "detail": "Stopped on an error" }),
        "SessionEnd" => json!({ "op": "activity", "do": "remove", "id": id }),
        _ => return None,
    })
}

/// What a tool step is doing, in a few words: "Editing dock.rs", "Running cargo".
fn doing(tool: &str, input: Option<&serde_json::Value>) -> String {
    let field = |key: &str| input.and_then(|i| i.get(key)).and_then(|v| v.as_str()).unwrap_or_default();
    let file = || field("file_path").rsplit(['\\', '/']).next().unwrap_or_default().to_string();
    match tool {
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => format!("Editing {}", file()),
        "Read" => format!("Reading {}", file()),
        "Bash" | "PowerShell" => format!("Running {}", field("command").split_whitespace().next().unwrap_or("a command")),
        "Grep" | "Glob" => "Searching the code".to_string(),
        "WebFetch" | "WebSearch" => "Looking on the web".to_string(),
        "Task" | "Agent" => "Working with a helper".to_string(),
        "" => "Working".to_string(),
        other => format!("Using {other}"),
    }
}

/// `nightsky activity set|end|remove <id> [--title T] [--detail D] [--progress P]
/// [--value V] [--app EXE] [--icon I] [--phase P] [--kind K] [--seconds-left S]
/// [--seconds-in S] [--quiet] [--failed]`
fn activity(args: &[&str]) -> Result<(), Error> {
    use serde_json::json;
    let (Some(what), Some(id)) = (args.first(), args.get(1)) else { return usage() };
    let mut message = json!({ "op": "activity", "do": what, "id": id });
    let mut rest = args[2..].iter();
    while let Some(flag) = rest.next() {
        let key = flag.trim_start_matches("--").replace('-', "_");
        match key.as_str() {
            "quiet" => message["quiet"] = json!(true),
            "failed" => message["ok"] = json!(false),
            // A percentage, always (so --progress 1 is 1%).
            "progress" => message["percent"] = json!(rest.next().and_then(|v| v.trim_end_matches('%').parse::<f64>().ok()).unwrap_or(0.0)),
            "seconds_left" | "seconds_in" => message[key.as_str()] = json!(rest.next().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0)),
            _ => message[key.as_str()] = json!(rest.next().copied().unwrap_or_default()),
        }
    }
    send(message)
}

/// `nightsky track -- <command>`: runs it, and while it runs it's on the island,
/// with how long it's taken; then done, or failed with its exit code.
fn track(args: &[&str]) -> Result<(), Error> {
    use serde_json::json;
    let args: Vec<&str> = args.iter().copied().skip_while(|a| *a == "--").collect();
    let Some((program, rest)) = args.split_first() else { return usage() };
    let id = format!("track:{}", std::process::id());
    let title = format!("{} {}", program, rest.first().copied().unwrap_or_default()).trim().to_string();
    let tell = |m: serde_json::Value| {
        if let Ok(mut c) = nightsky_ipc::Client::connect("cli") {
            let _ = c.send(&m);
        }
    };
    tell(json!({ "op": "activity", "do": "set", "id": id, "kind": "session", "title": title, "detail": "Running", "icon": "code", "seconds_in": 0 }));
    let started = std::time::Instant::now();
    let status = std::process::Command::new(program).args(rest).status();
    let secs = started.elapsed().as_secs();
    let took = if secs >= 60 { format!("{}m {}s", secs / 60, secs % 60) } else { format!("{secs}s") };
    match &status {
        // Ctrl+C stopped the command (this one stays up to say so).
        Ok(_) if STOP.load(Ordering::Acquire) => tell(json!({ "op": "activity", "do": "end", "id": id, "ok": false, "detail": format!("Stopped after {took}") })),
        Ok(s) if s.success() => tell(json!({ "op": "activity", "do": "end", "id": id, "detail": format!("Done in {took}") })),
        Ok(s) => tell(json!({ "op": "activity", "do": "end", "id": id, "ok": false, "detail": format!("Exit code {} after {took}", s.code().unwrap_or(-1)) })),
        Err(e) => tell(json!({ "op": "activity", "do": "end", "id": id, "ok": false, "detail": e.to_string() })),
    }
    std::process::exit(status.ok().and_then(|s| s.code()).unwrap_or(1));
}

/// Browser native messaging: length-prefixed JSON on stdin/stdout.
/// Page reports go to Project Night Sky; Project Night Sky's commands go to the page.
fn native_host() -> Result<(), Error> {
    use std::io::{Read, Write};
    let mut listen = nightsky_ipc::Client::connect("browser")?;
    let mut report = nightsky_ipc::Client::connect("browser-context")?;
    // The browser that started this bridge, for its downloads on the dock.
    let browser = nightsky_win::process::parent().unwrap_or_default();
    let own = browser.clone();
    std::thread::spawn(move || {
        let mut stdout = std::io::stdout();
        while let Ok(Some(message)) = listen.recv() {
            // A message for another browser's bridge (a button on its download) isn't this one's.
            if message.get("browser").and_then(|b| b.as_str()).is_some_and(|b| !b.eq_ignore_ascii_case(&own)) {
                continue;
            }
            let body = serde_json::to_vec(&message).unwrap_or_default();
            if stdout.write_all(&(body.len() as u32).to_le_bytes()).is_err() || stdout.write_all(&body).is_err() {
                std::process::exit(0);
            }
            let _ = stdout.flush();
        }
        std::process::exit(0);
    });
    let mut stdin = std::io::stdin();
    loop {
        let mut len = [0u8; 4];
        if stdin.read_exact(&mut len).is_err() {
            return Ok(());
        }
        let len = u32::from_le_bytes(len) as usize;
        if len > MOST_FROM_BROWSER {
            return Ok(());
        }
        let mut body = vec![0u8; len];
        if stdin.read_exact(&mut body).is_err() {
            return Ok(());
        }
        if let Ok(mut message @ serde_json::Value::Object(_)) = serde_json::from_slice(&body) {
            message["op"] = serde_json::json!("context");
            message["browser"] = serde_json::json!(browser);
            report.send(&message)?;
        }
    }
}

/// The extension only ever reports the page it's on.
const MOST_FROM_BROWSER: usize = 1 << 20;

/// The browser bridge's name, and the extension allowed to start it.
const HOST: &str = "app.nightsky.host";
const GECKO_ID: &str = "nightsky@theselfsa.github.io";
const CHROME_ORIGIN: &str = "chrome-extension://idnocbgfhbghcaghdadbmkjekdpmiefi/";
const MOZILLA_KEY: &str = "Software\\Mozilla\\NativeMessagingHosts\\app.nightsky.host";
const CHROMIUM_KEYS: [&str; 3] = [
    "Software\\Google\\Chrome\\NativeMessagingHosts\\app.nightsky.host",
    "Software\\Microsoft\\Edge\\NativeMessagingHosts\\app.nightsky.host",
    "Software\\BraveSoftware\\Brave-Browser\\NativeMessagingHosts\\app.nightsky.host",
];

/// Writes the native messaging manifests next to the log and registers them
/// for the current user (or removes both).
fn native_install(on: bool) -> Result<(), Error> {
    use nightsky_win::registry;
    let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Project Night Sky").join("native");
    if !on {
        registry::delete_key(MOZILLA_KEY);
        for key in CHROMIUM_KEYS {
            registry::delete_key(key);
        }
        let _ = std::fs::remove_dir_all(&dir);
        println!("browser bridge removed");
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    std::fs::create_dir_all(&dir)?;
    let manifest = |allow: (&str, &str)| {
        let mut m = serde_json::json!({
            "name": HOST,
            "description": "Project Night Sky browser bridge",
            "path": exe.display().to_string(),
            "type": "stdio",
        });
        m[allow.0] = serde_json::json!([allow.1]);
        serde_json::to_string_pretty(&m).unwrap_or_default()
    };
    let firefox = dir.join("firefox.json");
    let chromium = dir.join("chromium.json");
    std::fs::write(&firefox, manifest(("allowed_extensions", GECKO_ID)))?;
    std::fs::write(&chromium, manifest(("allowed_origins", CHROME_ORIGIN)))?;
    let register = |key: &str, file: &std::path::Path| {
        registry::set(key, "", &file.display().to_string()).map_err(|e| Error::Io(std::io::Error::other(e.to_string())))
    };
    register(MOZILLA_KEY, &firefox)?;
    for key in CHROMIUM_KEYS {
        register(key, &chromium)?;
    }
    // Vivaldi and Opera read Chrome's entry.
    println!("browser bridge registered for Zen, Firefox, Chrome, Edge, Brave, Vivaldi and Opera ({})", dir.display());
    Ok(())
}

/// What sound and Bluetooth audio need: Windows Audio and the Bluetooth service.
const AUDIO_SERVICES: [&str; 2] = ["Audiosrv", "bthserv"];

/// Whether a Windows service is running. A code, so any language of Windows reads
/// the same: state 4 is running.
fn service_runs(name: &str) -> bool {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let Ok(done) = std::process::Command::new("sc.exe").args(["query", name]).creation_flags(NO_WINDOW).output() else { return true };
    let text = String::from_utf8_lossy(&done.stdout);
    text.lines().filter(|l| l.contains(':')).any(|l| l.split_whitespace().rev().nth(1).is_some_and(|code| code == "4") && l.contains("RUNNING"))
}

/// Plays the test tone on whatever is the default output now.
fn audio_test() -> ExitCode {
    match nightsky_win::audio::Audio::new().and_then(|audio| audio.test_tone()) {
        Ok(true) => {
            println!("Played a tone on the default output");
            ExitCode::SUCCESS
        }
        Ok(false) => {
            println!("The default output refused it. nightsky audio check says why");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("nightsky: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Says how each sound output is doing, and repairs what can be when asked.
fn audio_check(repair: bool) -> ExitCode {
    let audio = match nightsky_win::audio::Audio::new() {
        Ok(audio) => audio,
        Err(e) => {
            eprintln!("nightsky: {e}");
            return ExitCode::FAILURE;
        }
    };
    let health = match audio.output_health() {
        Ok(health) => health,
        Err(e) => {
            eprintln!("nightsky: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut bad = false;
    if nightsky_win::system::bluetooth_on() == Some(false) {
        println!("Bluetooth is off");
    }
    for service in AUDIO_SERVICES {
        if !service_runs(service) {
            println!("The Windows service {service} isn't running");
            bad = true;
        }
    }
    for device in nightsky_win::bt_audio::list().unwrap_or_default() {
        let state = if device.connected { "connected" } else { "not connected" };
        println!("{}: {state}", device.name);
    }
    for mic in audio.mics().unwrap_or_default() {
        println!("{}: {}", mic.name, if mic.default { "microphone for calls" } else { "microphone" });
    }
    for output in &health {
        let state = if output.opens { "works" } else { "refuses sound" };
        let level = if output.muted { "muted".to_string() } else { format!("volume {:.0}%", output.volume * 100.0) };
        println!("{}: {state} (device {} Hz, mixer {} Hz, {level})", output.name, output.device_hz, output.mixer_hz);
        if output.name.contains("Hands-Free") {
            println!("  This is call quality. A2DP is the high quality route; close what's using its microphone");
        }
        if output.opens {
            continue;
        }
        if !output.repairable() {
            println!("  Project Night Sky doesn't know how to repair this one");
            bad = true;
        } else if !repair {
            println!("  The mixer's rate is out of date. nightsky audio repair fixes it");
            bad = true;
        } else {
            match audio.repair_output(&output.id) {
                Ok(true) => println!("  Repaired: it works now"),
                Ok(false) => {
                    println!("  Repair didn't help: it still refuses sound");
                    bad = true;
                }
                Err(e) => {
                    println!("  Couldn't repair it: {e}");
                    bad = true;
                }
            }
        }
    }
    if bad { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

#[cfg(test)]
mod tests {
    use super::{hook_activity, opens_a_session};

    #[test]
    fn a_hook_event_says_what_its_session_is_doing() {
        let event = |name: &str, extra: serde_json::Value| {
            let mut e = serde_json::json!({ "hook_event_name": name, "session_id": "s1", "cwd": "E:/Work/nightsky" });
            if let (Some(e), Some(x)) = (e.as_object_mut(), extra.as_object()) {
                e.extend(x.clone());
            }
            e
        };
        let start = hook_activity("claude", &event("UserPromptSubmit", serde_json::json!({}))).unwrap();
        assert_eq!(start["id"], "claude:s1");
        assert_eq!(start["title"], "Claude Code · nightsky");
        assert_eq!(start["seconds_in"], 0);
        let edit = hook_activity("claude", &event("PreToolUse", serde_json::json!({ "tool_name": "Edit", "tool_input": { "file_path": "E:/x/dock.rs" } }))).unwrap();
        assert_eq!(edit["detail"], "Editing dock.rs");
        let ask = hook_activity("claude", &event("Notification", serde_json::json!({ "message": "Claude needs your permission to use Bash" }))).unwrap();
        assert_eq!(ask["phase"], "needs_you");
        // The minute-later reminder after it's done isn't a question.
        assert!(hook_activity("claude", &event("Notification", serde_json::json!({ "message": "Claude is waiting for your input", "notification_type": "idle_prompt" }))).is_none());
        assert!(hook_activity("claude", &event("Notification", serde_json::json!({ "message": "Claude is waiting for your input" }))).is_none());
        assert_eq!(hook_activity("claude", &event("Stop", serde_json::json!({}))).unwrap()["do"], "end");
        assert_eq!(hook_activity("codex", &event("StopFailure", serde_json::json!({}))).unwrap()["ok"], false);
        assert!(hook_activity("claude", &event("SubagentStop", serde_json::json!({}))).is_none(), "a helper finishing isn't the session");
    }

    #[test]
    fn only_what_opens_a_session_stays_away_from_a_live_one() {
        for args in [&[][..], &["monitor"], &["info"], &["handback"], &["strength", "120"], &["vibrate", "1", "2"]] {
            assert!(opens_a_session(args), "{args:?}");
        }
        for args in [&["status"][..], &["pause"], &["quit"], &["keys", "status"], &["lock", "status"], &["strength"]] {
            assert!(!opens_a_session(args), "{args:?}");
        }
    }
}