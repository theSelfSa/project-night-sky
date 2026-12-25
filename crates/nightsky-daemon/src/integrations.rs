//! Network and process integrations, run on one worker thread so a slow
//! light or a closed OBS never stalls the dial: OBS (WebSocket v5), Govee
//! lights (LAN API), SignalRGB (local HTTP API) and hidden commands (adb...).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::os::windows::process::CommandExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use nightsky_engine::Integrations as Settings;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::island::{Island, Show};
use crate::log;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

enum Job {
    /// `did`: the (label, icon) the island names it by once it worked.
    Run { kind: String, arg: String, settings: Settings, did: Option<(String, String)> },
}

pub struct Integrations {
    jobs: Sender<Job>,
}

impl Integrations {
    /// Each action says on the island how it went: what it did once it
    /// worked, or what stood in the way.
    pub fn new(island: Island) -> Self {
        let (jobs, rx) = mpsc::channel::<Job>();
        let _ = std::thread::Builder::new().name("nightsky-integrations".into()).stack_size(256 * 1024).spawn(move || {
            let mut worker = Worker::default();
            for Job::Run { kind, arg, settings, did } in rx {
                let result = match kind.as_str() {
                    "exec" => exec(&arg),
                    "govee" => worker.govee(&arg, &settings),
                    "signalrgb" => signalrgb(&arg),
                    "obs" => worker.obs(&arg, &settings),
                    _ => Err(format!("unknown integration {kind}")),
                };
                match (result, did) {
                    (Ok(()), Some((label, icon))) => island.show(Show::Did { icon, label }),
                    (Ok(()), None) => {}
                    (Err(reason), did) => {
                        log::warn(format!("{kind}:{arg}: {reason}"));
                        let label = did.map_or_else(|| name(&kind).to_string(), |(label, _)| label);
                        island.show(Show::Failed { label, reason });
                    }
                }
            }
        });
        Self { jobs }
    }

    /// Queues an integration action; returns at once.
    pub fn run(&self, kind: &str, arg: &str, settings: &Settings, did: Option<(String, String)>) {
        let _ = self.jobs.send(Job::Run { kind: kind.into(), arg: arg.into(), settings: settings.clone(), did });
    }
}

/// What the island calls an integration when its action has no name.
fn name(kind: &str) -> &str {
    match kind {
        "obs" => "OBS",
        "govee" => "Govee lights",
        "signalrgb" => "SignalRGB",
        "exec" => "Command",
        other => other,
    }
}

/// After a failed search for lights, the next one waits this long: a knob
/// turned with no lights around would otherwise search on every notch.
const GOVEE_RETRY: Duration = Duration::from_secs(60);
/// Lights found this long ago are looked for again (one may have been added).
const GOVEE_REFRESH: Duration = Duration::from_secs(30 * 60);

#[derive(Default)]
struct Worker {
    /// The lights, and when they were found.
    govee: Option<(Govee, Instant)>,
    /// The last failed search: when, and why.
    govee_failed: Option<(Instant, String)>,
    obs: Option<tungstenite::WebSocket<TcpStream>>,
    next_request: u64,
}

/// `+10`, `-5` or `10` (absolute when unsigned).
fn amount(text: &str) -> Option<(bool, i32)> {
    let relative = text.starts_with('+') || text.starts_with('-');
    text.trim_start_matches('+').parse().ok().map(|v| (relative, v))
}

/// Runs a command line without a console window: `adb shell input keyevent 24`.
fn exec(command: &str) -> Result<(), String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in command.chars() {
        match c {
            '"' => quoted = !quoted,
            ' ' if !quoted => {
                if !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(c),
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    let (program, args) = parts.split_first().ok_or("empty command")?;
    std::process::Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot start {program}: {e}"))
}

// ---------------------------------------------------------------- Govee

struct Govee {
    socket: UdpSocket,
    lights: Vec<SocketAddr>,
    on: bool,
    brightness: i32,
    kelvin: i32,
}

impl Govee {
    fn connect(settings: &Settings) -> Result<Self, String> {
        // Replies come back on port 4002; only one app can listen there.
        let socket = UdpSocket::bind("0.0.0.0:4002").map_err(|e| format!("LAN port 4002 busy ({e}); close other Govee apps"))?;
        socket.set_read_timeout(Some(Duration::from_millis(1500))).map_err(|e| e.to_string())?;
        let mut lights: Vec<SocketAddr> =
            settings.govee.ips.iter().filter_map(|ip| format!("{ip}:4003").parse().ok()).collect();
        if lights.is_empty() {
            let scan = json!({ "msg": { "cmd": "scan", "data": { "account_topic": "reserve" } } }).to_string();
            socket.send_to(scan.as_bytes(), "239.255.255.250:4001").map_err(|e| e.to_string())?;
            let mut buf = [0u8; 2048];
            while let Ok((n, _)) = socket.recv_from(&mut buf) {
                let reply: Value = serde_json::from_slice(&buf[..n]).unwrap_or_default();
                if let Some(ip) = reply.pointer("/msg/data/ip").and_then(Value::as_str) {
                    if let Ok(addr) = format!("{ip}:4003").parse() {
                        lights.push(addr);
                    }
                }
            }
        }
        if lights.is_empty() {
            return Err("no lights found; turn on LAN Control in the Govee Home app".into());
        }
        log::info(format!("govee: {} light(s)", lights.len()));
        let mut govee = Self { socket, lights, on: true, brightness: 50, kelvin: 4000 };
        govee.read_status();
        Ok(govee)
    }

    fn read_status(&mut self) {
        let status = json!({ "msg": { "cmd": "devStatus", "data": {} } }).to_string();
        let _ = self.socket.send_to(status.as_bytes(), self.lights[0]);
        let mut buf = [0u8; 2048];
        if let Ok((n, _)) = self.socket.recv_from(&mut buf) {
            let reply: Value = serde_json::from_slice(&buf[..n]).unwrap_or_default();
            let data = reply.pointer("/msg/data");
            if let Some(b) = data.and_then(|d| d.get("brightness")).and_then(Value::as_i64) {
                self.brightness = b as i32;
            }
            if let Some(on) = data.and_then(|d| d.get("onOff")).and_then(Value::as_i64) {
                self.on = on == 1;
            }
            if let Some(k) = data.and_then(|d| d.get("colorTemInKelvin")).and_then(Value::as_i64).filter(|k| *k > 0) {
                self.kelvin = k as i32;
            }
        }
    }

    fn send(&self, cmd: &str, data: Value) -> Result<(), String> {
        let message = json!({ "msg": { "cmd": cmd, "data": data } }).to_string();
        for light in &self.lights {
            self.socket.send_to(message.as_bytes(), light).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

impl Worker {
    fn govee(&mut self, arg: &str, settings: &Settings) -> Result<(), String> {
        if self.govee.as_ref().is_some_and(|(_, at)| at.elapsed() > GOVEE_REFRESH) {
            self.govee = None;
        }
        if self.govee.is_none() {
            if let Some((at, why)) = &self.govee_failed {
                if at.elapsed() < GOVEE_RETRY {
                    return Err(why.clone());
                }
            }
            match Govee::connect(settings) {
                Ok(g) => {
                    self.govee = Some((g, Instant::now()));
                    self.govee_failed = None;
                }
                Err(why) => {
                    self.govee_failed = Some((Instant::now(), why.clone()));
                    return Err(why);
                }
            }
        }
        let (g, _) = self.govee.as_mut().expect("connected above");
        let (what, value) = arg.split_once(':').unwrap_or((arg, ""));
        match what {
            "toggle" | "on" | "off" => {
                g.on = match what {
                    "on" => true,
                    "off" => false,
                    _ => !g.on,
                };
                g.send("turn", json!({ "value": g.on as u8 }))
            }
            "brightness" => {
                let (relative, v) = amount(value).ok_or("brightness needs +N, -N or N")?;
                g.brightness = (if relative { g.brightness + v } else { v }).clamp(1, 100);
                g.send("brightness", json!({ "value": g.brightness }))
            }
            "temperature" => {
                let (relative, v) = amount(value).ok_or("temperature needs +N, -N or N")?;
                // Knob steps arrive as small numbers: one step = 100 K.
                let step = if relative && v.abs() < 100 { v * 100 } else { v };
                g.kelvin = (if relative { g.kelvin + step } else { step }).clamp(2000, 9000);
                g.send("colorwc", json!({ "color": { "r": 0, "g": 0, "b": 0 }, "colorTemInKelvin": g.kelvin }))
            }
            _ => Err(format!("unknown govee action {what} (toggle, on, off, brightness, temperature)")),
        }
    }
}

// ---------------------------------------------------------------- SignalRGB

fn http(method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let mut stream = TcpStream::connect_timeout(&"127.0.0.1:16038".parse().expect("valid address"), Duration::from_secs(1))
        .map_err(|_| "SignalRGB is not running, or its API is off (Settings > General)".to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).map_err(|e| e.to_string())?;
    let body = body.map(Value::to_string).unwrap_or_default();
    let request = format!(
        "{method} /api/v1{path} HTTP/1.1\r\nHost: localhost:16038\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).map_err(|e| e.to_string())?;
    let mut response = String::new();
    let _ = stream.read_to_string(&mut response);
    let status = response.split_whitespace().nth(1).unwrap_or("");
    if status == "403" {
        return Err("SignalRGB answered 403: this needs SignalRGB Pro".into());
    }
    let json_part = response.split_once("\r\n\r\n").map_or("", |(_, b)| b);
    Ok(serde_json::from_str(json_part).unwrap_or_default())
}

fn find_number(value: &Value, key: &str) -> Option<i64> {
    match value {
        Value::Object(map) => map.get(key).and_then(Value::as_i64).or_else(|| map.values().find_map(|v| find_number(v, key))),
        Value::Array(list) => list.iter().find_map(|v| find_number(v, key)),
        _ => None,
    }
}

fn signalrgb(arg: &str) -> Result<(), String> {
    let (what, value) = arg.split_once(':').unwrap_or((arg, ""));
    match what {
        "next" | "previous" | "shuffle" => http("POST", &format!("/lighting/{what}"), None).map(|_| ()),
        "on" | "off" => http("PATCH", "/lighting/enabled", Some(&json!({ "enabled": what == "on" }))).map(|_| ()),
        "brightness" => {
            let (relative, v) = amount(value).ok_or("brightness needs +N, -N or N")?;
            let now = if relative { find_number(&http("GET", "/lighting", None)?, "global_brightness").unwrap_or(50) as i32 } else { 0 };
            let level = (if relative { now + v } else { v }).clamp(0, 100);
            http("PATCH", "/lighting/global_brightness", Some(&json!({ "global_brightness": level }))).map(|_| ())
        }
        _ => Err(format!("unknown signalrgb action {what} (next, previous, shuffle, on, off, brightness)")),
    }
}

// ---------------------------------------------------------------- OBS

/// What OBS is doing: recording and streaming, each since when and whether paused.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ObsLive {
    pub recording: Option<(Instant, bool)>,
    pub streaming: Option<(Instant, bool)>,
}

/// OBS's watcher, for as long as this is kept.
pub struct ObsWatch {
    live: Arc<Mutex<ObsLive>>,
    wanted: Arc<AtomicBool>,
    wake: Sender<()>,
}

impl ObsWatch {
    /// What OBS was doing when last heard.
    pub fn now(&self) -> ObsLive {
        *self.live.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Whether anything shows it. Wanted again, OBS is looked for at once;
    /// not wanted, its thread sleeps.
    pub fn want(&self, on: bool) {
        if self.wanted.swap(on, Ordering::AcqRel) != on {
            let _ = self.wake.send(());
        }
    }
}

/// Waits until OBS is wanted, or `wait` is over when it is already; false when
/// the watch is gone.
fn obs_wanted(wanted: &AtomicBool, woken: &Receiver<()>, wait: Duration) -> bool {
    let mut next = woken.recv_timeout(wait);
    loop {
        match next {
            Err(RecvTimeoutError::Disconnected) => return false,
            _ if wanted.load(Ordering::Acquire) => return true,
            _ => next = woken.recv().map_err(|_| RecvTimeoutError::Disconnected),
        }
    }
}

/// Watches OBS while it runs and is wanted, for recording and streaming
/// starting and stopping: `tell` is called on its thread after each change.
pub fn watch_obs(settings: Arc<Mutex<Settings>>, wanted: bool, tell: impl Fn() + Send + 'static) -> ObsWatch {
    let live = Arc::new(Mutex::new(ObsLive::default()));
    let wanted = Arc::new(AtomicBool::new(wanted));
    let (wake, woken) = mpsc::channel();
    let watch = ObsWatch { live: live.clone(), wanted: wanted.clone(), wake };
    let shared = live;
    let _ = std::thread::Builder::new().name("nightsky-obs-watch".into()).spawn(move || {
        // Tries in a row that OBS turned away (a wrong password): it asks less often.
        let mut refused = 0u32;
        let set = |l: ObsLive| {
            let mut kept = shared.lock().unwrap_or_else(|p| p.into_inner());
            if *kept != l {
                *kept = l;
                drop(kept);
                tell();
            }
        };
        let mut wait = Duration::ZERO;
        while obs_wanted(&wanted, &woken, wait) {
            // Only while OBS is running, and quietly: a refused connection is normal.
            if nightsky_win::process::running("obs64.exe") {
                // The settings as they are now: a password changed in Settings is used next time.
                let mut settings = settings.lock().unwrap_or_else(|p| p.into_inner()).clone();
                if settings.obs.password.is_empty() {
                    settings.obs.password = nightsky_win::credential::read(nightsky_win::credential::OBS).unwrap_or_default();
                }
                let opened = obs_open(&settings, 64);
                refused = if opened.is_ok() { 0 } else { refused.saturating_add(1) };
                if let Ok(mut ws) = opened {
                    let mut l = ObsLive::default();
                    let since = |ms: Option<i64>| Instant::now().checked_sub(Duration::from_millis(ms.unwrap_or(0).max(0) as u64)).unwrap_or_else(Instant::now);
                    if let Ok(r) = obs_ask(&mut ws, "GetRecordStatus") {
                        if r.get("outputActive").and_then(Value::as_bool) == Some(true) {
                            l.recording = Some((since(r.get("outputDuration").and_then(Value::as_i64)), r.get("outputPaused").and_then(Value::as_bool) == Some(true)));
                        }
                    }
                    if let Ok(r) = obs_ask(&mut ws, "GetStreamStatus") {
                        if r.get("outputActive").and_then(Value::as_bool) == Some(true) {
                            l.streaming = Some((since(r.get("outputDuration").and_then(Value::as_i64)), false));
                        }
                    }
                    set(l);
                    loop {
                        match read_event(&mut ws) {
                            Ok(Some(event)) if event.get("op").and_then(Value::as_i64) == Some(5) => {
                                let kind = event.pointer("/d/eventType").and_then(Value::as_str).unwrap_or_default();
                                let state = event.pointer("/d/eventData/outputState").and_then(Value::as_str).unwrap_or_default();
                                let active = event.pointer("/d/eventData/outputActive").and_then(Value::as_bool).unwrap_or(false);
                                let slot = match kind {
                                    "RecordStateChanged" => &mut l.recording,
                                    "StreamStateChanged" => &mut l.streaming,
                                    _ => continue,
                                };
                                *slot = match (active, state, *slot) {
                                    (_, "OBS_WEBSOCKET_OUTPUT_PAUSED", Some((at, _))) => Some((at, true)),
                                    (_, "OBS_WEBSOCKET_OUTPUT_RESUMED", Some((at, _))) => Some((at, false)),
                                    (true, _, Some(was)) => Some(was),
                                    (true, _, None) => Some((Instant::now(), false)),
                                    (false, _, _) => None,
                                };
                                set(l);
                            }
                            Ok(Some(_)) => {}
                            // A read timing out is only quiet.
                            Ok(None) => {}
                            Err(_) => break,
                        }
                        if !wanted.load(Ordering::Acquire) || !nightsky_win::process::running("obs64.exe") {
                            break;
                        }
                    }
                }
            }
            set(ObsLive::default());
            wait = Duration::from_secs(5 * u64::from(refused.clamp(1, 12)));
        }
    });
    watch
}

/// Opens OBS's WebSocket and says who's asking, subscribed to `events`.
fn obs_open(settings: &Settings, events: u32) -> Result<tungstenite::WebSocket<TcpStream>, String> {
    let o = &settings.obs;
    let address: SocketAddr = format!("{}:{}", o.host, o.port).parse().map_err(|e| format!("bad OBS address: {e}"))?;
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(1)).map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(3))).map_err(|e| e.to_string())?;
    let (mut ws, _) = tungstenite::client(format!("ws://{}:{}", o.host, o.port), stream).map_err(|e| e.to_string())?;
    let hello = read_json(&mut ws)?;
    let mut identify = json!({ "op": 1, "d": { "rpcVersion": 1, "eventSubscriptions": events } });
    if let Some(auth) = hello.pointer("/d/authentication") {
        let challenge = auth.get("challenge").and_then(Value::as_str).unwrap_or_default();
        let salt = auth.get("salt").and_then(Value::as_str).unwrap_or_default();
        let b64 = base64::engine::general_purpose::STANDARD;
        let secret = b64.encode(Sha256::digest(format!("{}{salt}", o.password)));
        identify["d"]["authentication"] = json!(b64.encode(Sha256::digest(format!("{secret}{challenge}"))));
    }
    ws.send(tungstenite::Message::text(identify.to_string())).map_err(|e| e.to_string())?;
    let identified = read_json(&mut ws)?;
    if identified.get("op").and_then(Value::as_i64) != Some(2) {
        return Err("OBS refused the connection: check the OBS password in Project Night Sky settings".into());
    }
    Ok(ws)
}

/// One request on a watcher's own connection, skipping any events on the way.
fn obs_ask(ws: &mut tungstenite::WebSocket<TcpStream>, request: &str) -> Result<Value, String> {
    let message = json!({ "op": 6, "d": { "requestType": request, "requestId": request, "requestData": {} } });
    ws.send(tungstenite::Message::text(message.to_string())).map_err(|e| e.to_string())?;
    for _ in 0..20 {
        let reply = read_json(ws)?;
        if reply.pointer("/d/requestId").and_then(Value::as_str) == Some(request) {
            return Ok(reply.pointer("/d/responseData").cloned().unwrap_or_default());
        }
    }
    Err("no answer".into())
}

impl Worker {
    fn obs_connect(&mut self, settings: &Settings) -> Result<(), String> {
        let o = &settings.obs;
        let address: SocketAddr = format!("{}:{}", o.host, o.port).parse().map_err(|e| format!("bad OBS address: {e}"))?;
        let stream = TcpStream::connect_timeout(&address, Duration::from_secs(1))
            .map_err(|_| "OBS is not running, or its WebSocket server is off (Tools > WebSocket Server Settings)".to_string())?;
        stream.set_read_timeout(Some(Duration::from_secs(3))).map_err(|e| e.to_string())?;
        let (mut ws, _) = tungstenite::client(format!("ws://{}:{}", o.host, o.port), stream).map_err(|e| e.to_string())?;
        let hello = read_json(&mut ws)?;
        let mut identify = json!({ "op": 1, "d": { "rpcVersion": 1, "eventSubscriptions": 0 } });
        if let Some(auth) = hello.pointer("/d/authentication") {
            let challenge = auth.get("challenge").and_then(Value::as_str).unwrap_or_default();
            let salt = auth.get("salt").and_then(Value::as_str).unwrap_or_default();
            let b64 = base64::engine::general_purpose::STANDARD;
            let secret = b64.encode(Sha256::digest(format!("{}{salt}", o.password)));
            identify["d"]["authentication"] = json!(b64.encode(Sha256::digest(format!("{secret}{challenge}"))));
        }
        ws.send(tungstenite::Message::text(identify.to_string())).map_err(|e| e.to_string())?;
        let identified = read_json(&mut ws)?;
        if identified.get("op").and_then(Value::as_i64) != Some(2) {
            return Err("OBS refused the connection: check the OBS password in Project Night Sky settings".into());
        }
        self.obs = Some(ws);
        Ok(())
    }

    fn obs_request(&mut self, request: &str, data: Value) -> Result<Value, String> {
        self.next_request += 1;
        let id = self.next_request.to_string();
        let message = json!({ "op": 6, "d": { "requestType": request, "requestId": id, "requestData": data } });
        let ws = self.obs.as_mut().ok_or("not connected")?;
        ws.send(tungstenite::Message::text(message.to_string())).map_err(|e| e.to_string())?;
        loop {
            let reply = read_json(ws)?;
            if reply.pointer("/d/requestId").and_then(Value::as_str) == Some(id.as_str()) {
                let ok = reply.pointer("/d/requestStatus/result").and_then(Value::as_bool).unwrap_or(false);
                return if ok {
                    Ok(reply.pointer("/d/responseData").cloned().unwrap_or_default())
                } else {
                    Err(reply.pointer("/d/requestStatus/comment").and_then(Value::as_str).unwrap_or("request failed").to_string())
                };
            }
        }
    }

    fn obs(&mut self, arg: &str, settings: &Settings) -> Result<(), String> {
        for attempt in 0..2 {
            if self.obs.is_none() {
                self.obs_connect(settings)?;
            }
            match self.obs_command(arg) {
                Ok(()) => return Ok(()),
                // A dropped connection gets one fresh try.
                Err(e) if attempt == 0 && e.contains("connection") => self.obs = None,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn obs_command(&mut self, arg: &str) -> Result<(), String> {
        let (what, rest) = arg.split_once(':').unwrap_or((arg, ""));
        match what {
            "record" => self.obs_request("ToggleRecord", json!({})).map(|_| ()),
            "stream" => self.obs_request("ToggleStream", json!({})).map(|_| ()),
            // Only stops: on a view that's behind, a toggle could start one.
            "record_stop" => self.obs_request("StopRecord", json!({})).map(|_| ()),
            "stream_stop" => self.obs_request("StopStream", json!({})).map(|_| ()),
            "replay_save" => self.obs_request("SaveReplayBuffer", json!({})).map(|_| ()),
            "replay" => self.obs_request("ToggleReplayBuffer", json!({})).map(|_| ()),
            "mute" => self.obs_request("ToggleInputMute", json!({ "inputName": rest })).map(|_| ()),
            "scene" => {
                let list = self.obs_request("GetSceneList", json!({}))?;
                let current = list.get("currentProgramSceneName").and_then(Value::as_str).unwrap_or_default().to_string();
                // OBS lists scenes bottom-up; show them in the order the user sees.
                let mut names: Vec<String> = list
                    .get("scenes")
                    .and_then(Value::as_array)
                    .map(|s| s.iter().filter_map(|x| x.get("sceneName").and_then(Value::as_str).map(String::from)).collect())
                    .unwrap_or_default();
                names.reverse();
                let at = names.iter().position(|n| *n == current).unwrap_or(0);
                let target = match rest {
                    "next" => names.get((at + 1) % names.len().max(1)).cloned(),
                    "previous" => names.get((at + names.len().max(1) - 1) % names.len().max(1)).cloned(),
                    name => Some(name.to_string()),
                }
                .ok_or("no scenes")?;
                self.obs_request("SetCurrentProgramScene", json!({ "sceneName": target })).map(|_| ())
            }
            _ => Err(format!("unknown obs action {what} (record, stream, replay, replay_save, mute:<input>, scene:next|previous|<name>)")),
        }
    }
}

/// The next message for the watcher: `None` when the read only timed out.
fn read_event(ws: &mut tungstenite::WebSocket<TcpStream>) -> Result<Option<Value>, String> {
    loop {
        match ws.read() {
            Ok(tungstenite::Message::Text(text)) => return serde_json::from_str(text.as_str()).map(Some).map_err(|e| e.to_string()),
            Ok(tungstenite::Message::Close(_)) => return Err("connection closed by OBS".into()),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Ok(None),
            Err(e) => return Err(format!("connection: {e}")),
        }
    }
}

fn read_json(ws: &mut tungstenite::WebSocket<TcpStream>) -> Result<Value, String> {
    loop {
        match ws.read().map_err(|e| format!("connection: {e}"))? {
            tungstenite::Message::Text(text) => return serde_json::from_str(text.as_str()).map_err(|e| e.to_string()),
            tungstenite::Message::Close(_) => return Err("connection closed by OBS".into()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_and_numbers() {
        assert_eq!(amount("+10"), Some((true, 10)));
        assert_eq!(amount("-5"), Some((true, -5)));
        assert_eq!(amount("40"), Some((false, 40)));
        let v = json!({ "data": { "attributes": { "global_brightness": 73 } } });
        assert_eq!(find_number(&v, "global_brightness"), Some(73));
    }

    #[test]
    fn obs_is_looked_for_only_while_its_wanted_and_at_once_when_it_is_again() {
        let (wanted, (wake, woken)) = (Arc::new(AtomicBool::new(true)), mpsc::channel());
        assert!(obs_wanted(&wanted, &woken, Duration::ZERO), "wanted from the start");
        wanted.store(false, Ordering::Release);
        let (looks, looked) = mpsc::channel();
        let seen = wanted.clone();
        let thread = std::thread::spawn(move || {
            while obs_wanted(&seen, &woken, Duration::from_millis(5)) {
                let _ = looks.send(());
                // The next look is far off, unless something wakes it.
                if !obs_wanted(&seen, &woken, Duration::from_secs(60)) {
                    break;
                }
                let _ = looks.send(());
            }
        });
        assert!(looked.recv_timeout(Duration::from_millis(200)).is_err(), "not wanted: not looked for, however long it's been");
        wanted.store(true, Ordering::Release);
        wake.send(()).unwrap();
        assert!(looked.recv_timeout(Duration::from_secs(5)).is_ok());
        wake.send(()).unwrap();
        assert!(looked.recv_timeout(Duration::from_secs(5)).is_ok(), "woken before its wait is over");
        drop(wake);
        thread.join().unwrap();
    }

    #[test]
    fn obs_auth_matches_the_protocol_example() {
        // obs-websocket docs: password "supersecretpassword", salt and challenge below.
        let b64 = base64::engine::general_purpose::STANDARD;
        let secret = b64.encode(Sha256::digest("supersecretpasswordlM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI="));
        let auth = b64.encode(Sha256::digest(format!("{secret}+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=")));
        assert_eq!(auth, "1Ct943GAT+6YQUUX47Ia/ncufilbe6+oD6lY+5kaCu4=");
    }
}
