//! The mod host with made-up windows, media and files: every event, every
//! function, every refusal and every budget. Nothing here touches the real
//! screen, the network or another program.

use super::*;
use std::sync::atomic::AtomicUsize;

const CHIME_TOML: &str = include_str!("../../../../examples/mods/focus-chime/mod.toml");
const CHIME: &str = include_str!("../../../../examples/mods/focus-chime/main.luau");
const TINT_TOML: &str = include_str!("../../../../examples/mods/app-tint/mod.toml");
const TINT: &str = include_str!("../../../../examples/mods/app-tint/main.luau");

type Sent = Arc<Mutex<Vec<(String, Value)>>>;
type Drawn = Arc<Mutex<Vec<overlay::Order>>>;

/// What the made-up PC has.
#[derive(Clone, Default)]
struct World {
    front: FocusEvent,
    windows: Vec<WindowInfo>,
    media: Option<MediaNow>,
    admin: Vec<isize>,
    ours: Vec<isize>,
}

struct Rig {
    host: Host,
    sent: Sent,
    drawn: Drawn,
    world: Arc<Mutex<World>>,
    root: PathBuf,
}

static RIGS: AtomicUsize = AtomicUsize::new(0);

fn window(id: isize, exe: &str, program: &str, title: &str) -> WindowInfo {
    WindowInfo { id, exe: exe.into(), program: program.into(), title: title.into(), class: "Made".into(), at: (100, 50, 800, 600), state: "normal", monitor: 1, desktop: 1 }
}

fn rig() -> Rig {
    let world = Arc::new(Mutex::new(World {
        front: FocusEvent { id: 7, exe: "notepad.exe".into(), program: "Notepad".into(), title: "notes.txt".into(), ..Default::default() },
        windows: vec![window(7, "notepad.exe", "Notepad", "notes.txt"), window(42, "mspaint.exe", "Paint", "cat.png"), window(66, "regedit.exe", "Registry Editor", "")],
        media: Some(MediaNow { app: "Player".into(), title: "Made-up Song".into(), artist: "Nobody".into(), album: "Tests".into(), playing: true, position: Some(12.0), duration: Some(180.0) }),
        admin: vec![66],
        ours: vec![99],
    }));
    let (sent, drawn): (Sent, Drawn) = Default::default();
    let root = std::env::temp_dir().join(format!("nightsky-mods-rig-{}-{}", std::process::id(), RIGS.fetch_add(1, Ordering::Relaxed)));
    let w = |world: &Arc<Mutex<World>>| world.clone();
    let (a, b, c, d, e, f) = (w(&world), w(&world), w(&world), w(&world), w(&world), w(&world));
    let reads = Reads {
        focus: Box::new(move || a.lock().unwrap().front.clone()),
        windows: Box::new(move || b.lock().unwrap().windows.clone()),
        media: Box::new(move || c.lock().unwrap().media.clone()),
        check: Box::new(move |id| {
            let world = d.lock().unwrap();
            if world.ours.contains(&id) {
                Check::Ours
            } else if !world.windows.iter().any(|w| w.id == id) {
                Check::Gone
            } else if world.admin.contains(&id) {
                Check::Admin
            } else {
                Check::Fine
            }
        }),
        frame: Box::new(move |id| e.lock().unwrap().windows.iter().find(|w| w.id == id).map(|w| w.at)),
        describe: Box::new(move |id| f.lock().unwrap().windows.iter().find(|w| w.id == id).cloned()),
    };
    let (posts, draws) = (sent.clone(), drawn.clone());
    let out = Outlets {
        post: Box::new(move |id, m| posts.lock().unwrap().push((id.to_string(), m))),
        draw: Box::new(move |o| draws.lock().unwrap().push(o)),
        reads,
        store_root: root.clone(),
    };
    let host = Host {
        running: Vec::new(),
        failed: Vec::new(),
        out: Arc::new(out),
        context: Context::default(),
        gate: Gate::default(),
        sleeping: false,
        locked: false,
        status: Arc::new(Mutex::new(json!({}))),
        listening: Arc::new(AtomicU32::new(0)),
        known: HashMap::new(),
    };
    Rig { host, sent, drawn, world, root }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn glass_context() -> Context {
    Context { glass_on: true, glass_inside: vec!["notepad.exe".into()] }
}

impl Rig {
    fn sync(&mut self, wanted: Vec<Wanted>) {
        self.host.sync(wanted, glass_context());
        self.host.turn(Instant::now());
    }

    /// Past the gate, as it would be once its turn came.
    fn deliver(&mut self, e: Event) {
        self.host.deliver(e, 0);
        self.host.turn(Instant::now());
    }

    fn job(&mut self, e: Event) {
        self.host.job(Job::Event(e));
        self.host.turn(Instant::now());
    }

    /// Everything posted but the listen news.
    fn posts(&self) -> Vec<Value> {
        self.sent.lock().unwrap().iter().filter(|(_, m)| m["op"] != "mods_listen").map(|(_, m)| m.clone()).collect()
    }

    /// The text of each notice, as `nightsky.notify(title, text)` reports.
    fn said(&self) -> Vec<String> {
        self.posts().iter().filter(|m| m["op"] == "notify").map(|m| format!("{}|{}", m["title"].as_str().unwrap_or(""), m["text"].as_str().unwrap_or(""))).collect()
    }

    fn clear(&self) {
        self.sent.lock().unwrap().clear();
        self.drawn.lock().unwrap().clear();
    }

    fn drawn(&self) -> Vec<overlay::Order> {
        self.drawn.lock().unwrap().clone()
    }

    fn running(&self, id: &str) -> &Running {
        self.host.running.iter().find(|r| r.id() == id).expect("running")
    }
}

fn wanted(toml: &str, folder: &str, source: &str, granted: &[&str], stored: &str) -> Wanted {
    let manifest = Manifest::parse(toml, folder).unwrap();
    let settings = manifest.values(Some(&stored.parse().unwrap())).values;
    let mut hash = DefaultHasher::new();
    source.hash(&mut hash);
    Wanted { manifest, source: source.into(), files: Vec::new(), granted: granted.iter().map(|g| g.to_string()).collect(), settings, stamp: hash.finish() }
}

fn manifest(id: &str, permissions: &[&str], extra: &str) -> String {
    let list: Vec<String> = permissions.iter().map(|p| format!("\"{p}\"")).collect();
    format!("id = \"{id}\"\nname = \"Tester\"\nversion = \"1.0.0\"\nauthor = \"Me\"\nnightsky = \">=1.0.0\"\napi = 1\npermissions = [{}]\n{extra}", list.join(", "))
}

/// A mod called tester with these permissions, all granted, and this Luau.
fn tester(permissions: &[&str], source: &str) -> Wanted {
    wanted(&manifest("tester", permissions, ""), "tester", source, permissions, "")
}

const ALL: [&str; 11] = ["windows.read", "windows.control", "actions", "programs", "input.send", "input.hotkeys", "input.dial", "media", "island", "overlay", "glass"];

fn chime(stored: &str) -> Wanted {
    wanted(CHIME_TOML, "focus-chime", CHIME, &["windows.read", "island"], stored)
}

fn front(exe: &str, program: &str) -> FocusEvent {
    FocusEvent { id: 42, exe: exe.into(), program: program.into(), title: "main.rs".into(), ..Default::default() }
}

// --- What the prototype had, kept ---

#[test]
fn focus_reaches_the_handler_and_a_chip_is_posted() {
    let mut rig = rig();
    rig.sync(vec![chime("quiet_ms = 0")]);
    assert_eq!(rig.host.running.len(), 1);
    for f in [front("Code.exe", "Visual Studio Code"), front("Code.exe", "Visual Studio Code"), front("notepad.exe", "Notepad"), front("windowsterminal.exe", "")] {
        rig.deliver(Event::Focus(f));
    }
    let posts = rig.posts();
    assert_eq!(posts.len(), 2, "the same app twice is one chip, and notepad isn't listed: {posts:?}");
    assert_eq!(posts[0], json!({ "op": "chip", "label": "Focus chime · Now in Visual Studio Code", "icon": "apps", "tone": "plain" }), "a chip says whose it is");
    assert_eq!(posts[1]["label"], "Focus chime · Now in windowsterminal.exe", "no program name: the file name");
}

#[test]
fn new_settings_reach_the_mod_without_a_reload() {
    let mut rig = rig();
    rig.sync(vec![chime("quiet_ms = 0")]);
    rig.sync(vec![chime("quiet_ms = 0\nstyle = \"notice\"\nwith_title = true\nmessage = \"In {app}\"")]);
    rig.deliver(Event::Focus(front("Code.exe", "Code")));
    assert_eq!(rig.posts()[0], json!({ "op": "notify", "title": "Focus chime · In Code", "text": "main.rs" }));
    assert_eq!(rig.running("focus-chime").strikes.len(), 0, "the VM was kept: no reload");
}

#[test]
fn focus_chime_counts_in_its_store_and_its_command_resets_them() {
    let mut rig = rig();
    let counting = "quiet_ms = 0
message = \"{app} #{count}\"";
    rig.sync(vec![chime(counting)]);
    for f in [front("Code.exe", "Code"), front("notepad.exe", ""), front("Code.exe", "Code")] {
        rig.deliver(Event::Focus(f));
    }
    let labels: Vec<Value> = rig.posts().iter().map(|m| m["label"].clone()).collect();
    assert_eq!(labels, [json!("Focus chime · Code #1"), json!("Focus chime · Code #2")]);
    // The count outlives the mod: off and on again, it goes on from 2.
    rig.sync(Vec::new());
    rig.sync(vec![chime(counting)]);
    rig.clear();
    rig.deliver(Event::Focus(front("Code.exe", "Code")));
    assert_eq!(rig.posts()[0]["label"], "Focus chime · Code #3");
    rig.job(Event::Command { to: "focus-chime".into(), name: "reset".into(), input: None });
    rig.deliver(Event::Focus(front("WindowsTerminal.exe", "Terminal")));
    rig.deliver(Event::Focus(front("Code.exe", "Code")));
    assert_eq!(rig.posts().last().unwrap()["label"], "Focus chime · Code #1", "reset started the counts again");
}

#[test]
fn what_isnt_granted_is_refused_with_its_line() {
    let mut rig = rig();
    // No windows.read: registering for focus fails at load, with its line.
    rig.sync(vec![wanted(CHIME_TOML, "focus-chime", CHIME, &["island"], "")]);
    assert!(rig.host.running.is_empty());
    let posts = rig.posts();
    assert_eq!(posts[0]["title"], "Mod Focus chime couldn't start");
    let text = posts[0]["text"].as_str().unwrap();
    assert!(text.contains("focus needs the windows.read permission") && text.contains("main.luau:23"), "{text}");
    assert_eq!(rig.host.status.lock().unwrap()["mods"][0]["state"], "failed", "Settings sees why");
    // A grant the manifest doesn't ask for counts for nothing either.
    rig.clear();
    let source = "nightsky.on('start', function() nightsky.chip('hi') end)";
    rig.sync(vec![wanted(&CHIME_TOML.replace("\"windows.read\", \"island\"", "\"windows.read\""), "focus-chime", source, &["windows.read", "island"], "")]);
    assert!(rig.posts()[0]["text"].as_str().unwrap().contains("nightsky.chip needs the island permission"));
}

#[test]
fn every_function_of_a_permission_not_granted_says_which() {
    let checks = [
        ("nightsky.notify('x')", "nightsky.notify needs the island permission"),
        ("nightsky.activity.start('a', { title = 'x' })", "nightsky.activity.start needs the island permission"),
        ("nightsky.focus()", "nightsky.focus needs the windows.read permission"),
        ("nightsky.windows.list()", "nightsky.windows.list needs the windows.read permission"),
        ("nightsky.windows.close(7)", "nightsky.windows.close needs the windows.control permission"),
        ("nightsky.windows.to_desktop(7, 2)", "nightsky.windows.to_desktop needs the windows.control permission"),
        ("nightsky.run('desktop:next')", "needs the actions permission"),
        ("nightsky.keys('ctrl+c')", "nightsky.keys needs the input.send permission"),
        ("nightsky.text('hi')", "nightsky.text needs the input.send permission"),
        ("nightsky.media()", "nightsky.media needs the media permission"),
        ("nightsky.overlay.new({ x = 0, y = 0, w = 10, h = 10 })", "nightsky.overlay.new needs the overlay permission"),
        ("nightsky.glass.backdrop('notepad.exe')", "nightsky.glass.backdrop needs the glass permission"),
        ("nightsky.on('media', print)", "media needs the media permission"),
        ("nightsky.on('dial', print)", "dial needs the input.dial permission"),
        ("nightsky.on('hotkey', print)", "hotkey needs the input.hotkeys permission"),
        ("nightsky.on('overlay_click', print)", "overlay_click needs the overlay permission"),
        ("nightsky.on('activity_action', print)", "activity_action needs the island permission"),
        ("nightsky.on('window_moved', print)", "window_moved needs the windows.read permission"),
    ];
    for (source, why) in checks {
        let mut rig = rig();
        rig.sync(vec![tester(&[], source)]);
        let text = rig.posts()[0]["text"].as_str().unwrap().to_string();
        assert!(text.contains(why) && text.contains("main.luau:1"), "{source}: {text}");
    }
}

#[test]
fn a_mod_cant_change_its_settings_or_the_nightsky_table() {
    let mut rig = rig();
    for source in ["nightsky.settings.style = 'x'", "nightsky.chip = nil", "table.insert(nightsky.settings.apps, 'evil.exe')", "nightsky.on('nope', print)", "io.open('C:/x')", "nightsky.store.x = 1", "nightsky.windows.list = nil"] {
        rig.sync(vec![wanted(CHIME_TOML, "focus-chime", source, &["windows.read", "island"], "")]);
        assert!(rig.host.running.is_empty(), "{source} loaded");
    }
    assert_eq!(rig.posts().len(), 7);
}

#[test]
fn a_runaway_handler_is_stopped_and_five_strikes_stop_the_mod() {
    let mut rig = rig();
    let source = "nightsky.on('focus', function(w) if w.exe == 'loop.exe' then while true do end end error('bad ' .. w.exe) end)";
    rig.sync(vec![wanted(CHIME_TOML, "focus-chime", source, &["windows.read", "island"], "")]);
    let started = Instant::now();
    rig.deliver(Event::Focus(front("loop.exe", "")));
    assert!(started.elapsed() < Duration::from_secs(2), "the budget stopped the loop");
    assert_eq!(rig.running("focus-chime").strikes.len(), 1);
    for _ in 0..4 {
        rig.deliver(Event::Focus(front("a.exe", "")));
    }
    assert!(rig.running("focus-chime").stopped.is_some());
    let posts = rig.posts();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0]["title"], "Mod Focus chime stopped");
    assert!(posts[0]["text"].as_str().unwrap().contains("bad a.exe"));
    let status = rig.host.status.lock().unwrap().clone();
    assert_eq!(status["mods"][0]["state"], "stopped");
    assert!(status["mods"][0]["error"].as_str().unwrap().contains("bad a.exe"), "the row shows the error");
    // Stopped means stopped: no more calls, so no more strikes.
    rig.deliver(Event::Focus(front("a.exe", "")));
    assert_eq!(rig.running("focus-chime").strikes.len(), 5);
    // Start again, from Settings.
    rig.host.job(Job::Restart("focus-chime".into()));
    assert!(rig.running("focus-chime").stopped.is_none());
    // A change to its files starts it afresh too.
    rig.deliver(Event::Focus(front("a.exe", "")));
    let fixed = wanted(CHIME_TOML, "focus-chime", "nightsky.on('focus', function() end)", &["windows.read", "island"], "");
    rig.sync(vec![fixed]);
    assert!(rig.running("focus-chime").stopped.is_none());
    assert_eq!(rig.running("focus-chime").strikes.len(), 0);
}

#[test]
fn off_runs_stop_and_memory_is_capped() {
    let mut rig = rig();
    let source = "nightsky.on('stop', function(s) nightsky.notify('bye', s.reason) end)";
    rig.sync(vec![wanted(CHIME_TOML, "focus-chime", source, &["windows.read", "island"], "")]);
    rig.sync(Vec::new());
    assert!(rig.host.running.is_empty());
    assert_eq!(rig.posts()[0], json!({ "op": "notify", "title": "Focus chime · bye", "text": "off" }));
    // focus-chime asks for 4 MB.
    let hog = "local t = {} for i = 1, 100000 do t[i] = string.rep('x', 1024) end";
    rig.sync(vec![wanted(CHIME_TOML, "focus-chime", hog, &[], "")]);
    assert!(rig.host.running.is_empty());
    assert!(rig.posts()[1]["text"].as_str().unwrap().contains("memory"));
}

#[test]
fn app_tint_draws_over_the_window_and_its_key_switches_it() {
    let mut rig = rig();
    rig.sync(vec![wanted(TINT_TOML, "app-tint", TINT, &["windows.read", "overlay", "input.hotkeys"], "")]);
    assert_eq!(rig.host.running.len(), 1);
    rig.deliver(Event::Focus(front("mspaint.exe", "Paint")));
    let drawn = rig.drawn();
    let key = ("app-tint".to_string(), 1);
    assert_eq!(drawn[0], overlay::Order::Open { key: key.clone(), spec: overlay::Spec { place: overlay::Place::Window { id: 42, inset: 0.0 }, w: 0.0, h: 0.0, clickable: false } });
    let overlay::Order::Present { shapes, .. } = &drawn[1] else { panic!("{drawn:?}") };
    assert_eq!(shapes[0], overlay::Prim::Rect { x: 0.0, y: 0.0, w: 800.0, h: 600.0, radius: 0.0, fill: Some(overlay::Colour::Rgb(0x232323, 0x3A as f32 / 255.0)), stroke: None, width: 1.0 }, "the window's size");
    assert_eq!(drawn[2], overlay::Order::Show { key: key.clone(), on: true });
    // Its hotkey field is one Project Night Sky takes for it.
    let w = wanted(TINT_TOML, "app-tint", TINT, &["input.hotkeys"], "");
    assert_eq!(nightsky_engine::mods::trigger_keys(&w.manifest, &w.settings), [("toggle".to_string(), "ctrl+alt+t".to_string())]);
    rig.clear();
    rig.deliver(Event::Hotkey { to: "app-tint".into(), key: "toggle".into() });
    assert_eq!(rig.drawn(), [overlay::Order::Show { key, on: false }], "off: hidden");
}

#[test]
fn the_mods_folder_is_read_and_checked() {
    let root = std::env::temp_dir().join(format!("nightsky-mods-test-{}", std::process::id()));
    let dir = root.join("focus-chime");
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    // Made for any Project Night Sky here: the example asks for the first release with mods.
    std::fs::write(dir.join("mod.toml"), CHIME_TOML.replace("nightsky = \">=1.2.0\"", "nightsky = \">=1.0.0\"")).unwrap();
    std::fs::write(dir.join("main.luau"), CHIME).unwrap();
    std::fs::write(dir.join("lib").join("words.luau"), "return { hi = 'hello' }").unwrap();
    std::fs::write(dir.join("lib").join("con.luau"), "return 1").unwrap();
    let config = Config::parse("[mods.focus-chime]\non = true\ngranted = [\"windows.read\", \"island\"]\n[mods.focus-chime.settings]\nstyle = \"loud\"\n[mods.app-tint]\non = true\n[mods.missing-one]\non = false\n").unwrap();
    let found = super::wanted(&root, &config);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(found.len(), 1, "app-tint isn't in the folder; missing-one is off");
    // One this Project Night Sky can't run isn't started.
    let old = root.with_extension("old");
    std::fs::create_dir_all(old.join("focus-chime")).unwrap();
    std::fs::write(old.join("focus-chime").join("mod.toml"), CHIME_TOML.replace("nightsky = \">=1.2.0\"", "nightsky = \">=9.0.0\"")).unwrap();
    std::fs::write(old.join("focus-chime").join("main.luau"), CHIME).unwrap();
    assert!(super::wanted(&old, &config).is_empty());
    let _ = std::fs::remove_dir_all(&old);
    assert_eq!(found[0].settings["style"].as_str(), Some("chip"), "a wrong value falls back");
    assert_eq!(found[0].granted, ["windows.read", "island"]);
    assert_eq!(found[0].files, [("lib/words.luau".to_string(), "return { hi = 'hello' }".to_string())], "a device name isn't a file a mod can have");
}

// --- Events ---

/// A mod listening to everything, saying what each handler got.
const EVERY: &str = r##"
local function say(name, t)
    local parts = {}
    for k, v in t do
        table.insert(parts, k .. "=" .. tostring(v))
    end
    table.sort(parts)
    nightsky.notify(name, table.concat(parts, ","))
end
for _, name in { "focus", "window_opened", "window_closed", "window_moved", "desktop", "media", "power", "sleep", "wake", "lock", "unlock", "network", "theme", "hotkey", "command", "dial", "activity_action", "overlay_click" } do
    nightsky.on(name, function(t) say(name, t) end)
end
"##;

#[test]
fn every_event_reaches_its_handler_with_its_payload() {
    let mut rig = rig();
    rig.sync(vec![tester(&ALL, EVERY)]);
    let listens = rig.host.status.lock().unwrap()["mods"][0]["listens"].as_array().unwrap().len();
    assert_eq!(listens, 18, "Settings sees what it listens to");
    let events = [
        (Event::Focus(front("Code.exe", "Code")), "focus|class=,exe=Code.exe,fullscreen=false,game=false,id=42,program=Code,title=main.rs,url="),
        // Sources send only an id; the rest is read here.
        (Event::WindowOpened(WindowInfo { id: 7, ..Default::default() }), "window_opened|class=Made,exe=notepad.exe,id=7,program=Notepad,title=notes.txt"),
        (Event::WindowMoved(WindowInfo { id: 7, ..Default::default() }), "window_moved|exe=notepad.exe,h=600,id=7,monitor=1,state=normal,w=800,x=100,y=50"),
        // Seen opening, so its program is known when it's gone.
        (Event::WindowClosed { id: 7, exe: String::new() }, "window_closed|exe=notepad.exe,id=7"),
        (Event::Desktop { index: 2, id: "ab".into(), name: "Work".into(), count: 3 }, "desktop|count=3,id=ab,index=2,name=Work"),
        (Event::Media(Some(MediaNow { app: "Player".into(), title: "Song".into(), artist: "Band".into(), album: "LP".into(), playing: true, position: None, duration: None })), "media|album=LP,app=Player,artist=Band,playing=true,title=Song"),
        (Event::Media(None), "media|album=,app=,artist=,playing=false,title="),
        (Event::Power { on_charger: Some(false), percent: Some(41), saver: true }, "power|on_charger=false,percent=41,saver=true"),
        (Event::Network { connected: true, kind: "wifi" }, "network|connected=true,kind=wifi"),
        (Event::Theme { dark: true, accent: "#FFB347".into() }, "theme|accent=#FFB347,mode=dark"),
        (Event::Hotkey { to: "tester".into(), key: "toggle".into() }, "hotkey|key=toggle"),
        (Event::Command { to: "tester".into(), name: "volume".into(), input: Some("+1".into()) }, "command|input=1,name=volume"),
        (Event::Command { to: "tester".into(), name: "say".into(), input: Some("hello".into()) }, "command|input=hello,name=say"),
        (Event::Dial { control: "knob", pressed: true, right: true }, "dial|control=knob,pressed=true,right=true"),
        (Event::ActivityAction { to: "tester".into(), id: "build".into(), name: "stop".into() }, "activity_action|id=build,name=stop"),
        (Event::OverlayClick { to: "tester".into(), overlay: 1, region: "ok".into(), x: 3.0, y: 4.5 }, "overlay_click|overlay=1,region=ok,x=3,y=4.5"),
        (Event::Sleep, "sleep|"),
        (Event::Wake, "wake|"),
        (Event::Lock, "lock|"),
        (Event::Unlock, "unlock|"),
    ];
    for (e, want) in events {
        rig.clear();
        rig.deliver(e.clone());
        assert_eq!(rig.said(), [format!("Tester · {want}")], "{e:?}");
    }
    // A window Project Night Sky can't read (gone already, or its own) isn't told.
    rig.clear();
    rig.deliver(Event::WindowOpened(WindowInfo { id: 12345, ..Default::default() }));
    assert!(rig.said().is_empty());
}

#[test]
fn events_for_one_mod_reach_only_it() {
    let mut rig = rig();
    let say = "nightsky.on('command', function(c) nightsky.notify(nightsky.mod.id, c.name) end)";
    let other = wanted(&manifest("other", &["island"], ""), "other", say, &["island"], "");
    rig.sync(vec![tester(&["island"], say), other]);
    rig.deliver(Event::Command { to: "other".into(), name: "go".into(), input: None });
    assert_eq!(rig.said(), ["Tester · other|go"]);
}

#[test]
fn mod_actions_name_a_command_or_an_activity_button() {
    assert_eq!(command_event("tester:build"), Some(Event::Command { to: "tester".into(), name: "build".into(), input: None }));
    assert_eq!(command_event("tester:knob:-1"), Some(Event::Command { to: "tester".into(), name: "knob".into(), input: Some("-1".into()) }));
    assert_eq!(command_event("tester:@activity\nbuild\nstop"), Some(Event::ActivityAction { to: "tester".into(), id: "build".into(), name: "stop".into() }));
    assert_eq!(command_event("Not An Id:x"), None);
    assert_eq!(command_event("tester:"), None);
    assert_eq!(Event::Command { to: "t".into(), name: "k".into(), input: Some("-1".into()) }.payload()["input"], json!(-1.0), "a knob's turn is a number");
}

#[test]
fn sleep_wake_lock_and_unlock_always_reach_the_host() {
    let listening = AtomicU32::new(0);
    for e in [Event::Sleep, Event::Wake, Event::Lock, Event::Unlock] {
        assert!(wanted_now(&e, &listening), "timers pause on {e:?} even with nobody listening");
    }
    assert!(!wanted_now(&Event::Network { connected: true, kind: "wifi" }, &listening), "nobody listens: not even sent");
    listening.store(Kind::Network.bit(), Ordering::Release);
    assert!(wanted_now(&Event::Network { connected: true, kind: "wifi" }, &listening));
}

#[test]
fn the_gate_keeps_each_kind_to_its_rate() {
    let mut gate = Gate::default();
    let t0 = Instant::now();
    let ms = |n: u64| t0 + Duration::from_millis(n);
    // Focus: the latest, at most one per 50 ms.
    assert!(gate.admit(Event::Focus(front("a.exe", "")), t0).is_some());
    assert!(gate.admit(Event::Focus(front("b.exe", "")), ms(10)).is_none());
    assert!(gate.admit(Event::Focus(front("c.exe", "")), ms(20)).is_none());
    assert!(gate.due(ms(40)).is_empty());
    assert_eq!(gate.next_due(), Some(ms(50)));
    assert_eq!(gate.due(ms(50)), [Event::Focus(front("c.exe", ""))], "the latest won");
    // Moves: per window, one per 100 ms.
    let moved = |id| Event::WindowMoved(WindowInfo { id, ..Default::default() });
    assert!(gate.admit(moved(1), t0).is_some());
    assert!(gate.admit(moved(2), t0).is_some(), "another window isn't held");
    assert!(gate.admit(moved(1), ms(10)).is_none());
    // Media: at most 4 a second.
    assert!(gate.admit(Event::Media(None), t0).is_some());
    assert!(gate.admit(Event::Media(None), ms(100)).is_none());
    // Opened windows: 50 a second; the next after says how many were dropped.
    let opened = |id| Event::WindowOpened(WindowInfo { id, ..Default::default() });
    let admitted = (0..52).filter(|i| gate.admit(opened(*i), t0).is_some()).count();
    assert_eq!(admitted, 50);
    assert_eq!(gate.admit(opened(99), ms(1000)).map(|(_, dropped)| dropped), Some(2));
    // Dial: 60 a second.
    let dial = Event::Dial { control: "knob", pressed: true, right: true };
    assert_eq!((0..61).filter(|_| gate.admit(dial.clone(), ms(2000)).is_some()).count(), 60);
    // News that only matters when it changes.
    let desk = |i| Event::Desktop { index: i, id: "x".into(), name: "D".into(), count: 2 };
    assert!(gate.admit(desk(1), t0).is_some());
    assert!(gate.admit(desk(1), ms(5000)).is_none());
    assert!(gate.admit(desk(2), ms(5000)).is_some());
    let power = Event::Power { on_charger: Some(true), percent: Some(80), saver: false };
    assert!(gate.admit(power.clone(), t0).is_some());
    assert!(gate.admit(power, t0).is_none());
    let net = Event::Network { connected: false, kind: "none" };
    assert!(gate.admit(net.clone(), t0).is_some());
    assert!(gate.admit(net, t0).is_none());
    let theme = Event::Theme { dark: true, accent: "#000000".into() };
    assert!(gate.admit(theme.clone(), t0).is_some());
    assert!(gate.admit(theme, t0).is_none());
}

#[test]
fn a_full_queue_drops_the_oldest_latest_wins_first_then_counts_the_rest() {
    let mut rig = rig();
    rig.sync(vec![tester(&["island", "windows.read"], "nightsky.on('command', function(c) if c.dropped then nightsky.notify('dropped', tostring(c.dropped)) end end) nightsky.on('focus', function() end)")]);
    let r = rig.host.running.first_mut().unwrap();
    r.enqueue(Event::Focus(front("a.exe", "")), 0);
    r.enqueue(Event::Focus(front("b.exe", "")), 0);
    assert_eq!(r.queue.len(), 1, "a waiting focus is replaced, not queued twice");
    for i in 0..300 {
        r.enqueue(Event::Command { to: "tester".into(), name: format!("c{i}"), input: None }, 0);
    }
    assert_eq!(r.queue.len(), MOST_QUEUED);
    assert!(r.queue.iter().all(|(e, _)| e.kind() == Kind::Command), "the focus made room first");
    assert_eq!(r.dropped, 300 - 256);
    rig.host.turn(Instant::now());
    assert_eq!(rig.said()[0], "Tester · dropped|44", "the next one says how many it missed");
}

// --- Always there ---

#[test]
fn timers_run_cancel_and_pause_while_locked() {
    let mut rig = rig();
    let source = r##"
        local n = 0
        local tick = nightsky.every(250, function() n += 1 nightsky.notify("tick", tostring(n)) end)
        nightsky.after(50, function() nightsky.notify("once") end)
        local gone = nightsky.after(60, function() nightsky.notify("never") end)
        gone:cancel()
        assert(not pcall(nightsky.after, 10, print), "too short")
        assert(not pcall(nightsky.every, 100, print), "too short")
        local ok, err = pcall(function() for i = 1, 20 do nightsky.after(1000, print) end end)
        assert(not ok and string.find(tostring(err), "at most 16 timers", 1, true), tostring(err))
        nightsky.on("command", function() tick:cancel() end)
    "##;
    rig.sync(vec![tester(&["island"], source)]);
    assert!(rig.host.failed.is_empty(), "{:?}", rig.posts());
    let now = Instant::now();
    rig.host.turn(now + Duration::from_millis(100));
    assert_eq!(rig.said(), ["Tester · once|"]);
    rig.clear();
    rig.host.turn(now + Duration::from_millis(300));
    assert_eq!(rig.said(), ["Tester · tick|1"]);
    // Locked: timers wait.
    rig.clear();
    rig.host.job(Job::Event(Event::Lock));
    rig.host.turn(now + Duration::from_millis(700));
    assert!(rig.said().is_empty());
    assert!(rig.host.running[0].next_due(true).is_none(), "nothing wakes the thread while locked");
    rig.host.job(Job::Event(Event::Unlock));
    rig.host.turn(now + Duration::from_millis(800));
    assert_eq!(rig.said(), ["Tester · tick|2"]);
    // Cancelled: no more.
    rig.clear();
    rig.deliver(Event::Command { to: "tester".into(), name: "x".into(), input: None });
    rig.host.turn(now + Duration::from_secs(5));
    assert!(rig.said().is_empty());
}

#[test]
fn what_a_mod_knows_of_itself_and_nightsky() {
    let mut rig = rig();
    rig.sync(vec![tester(&["island"], "nightsky.notify(nightsky.mod.id .. ' ' .. nightsky.mod.name .. ' ' .. nightsky.mod.version, nightsky.version.nightsky .. ' api ' .. nightsky.version.api .. ' ' .. tostring(nightsky.time() >= 0))")]);
    assert_eq!(rig.said(), [format!("Tester · tester Tester 1.0.0|{} api 1 true", env!("CARGO_PKG_VERSION"))]);
}

#[test]
fn logging_and_sending_are_paced() {
    let mut rig = rig();
    rig.sync(vec![tester(&["island"], "nightsky.on('command', function(c) if c.name == 'log' then for i = 1, 25 do nightsky.log('line') end else for i = 1, 200 do nightsky.notify('n') end end end)")]);
    rig.deliver(Event::Command { to: "tester".into(), name: "log".into(), input: None });
    assert!(rig.running("tester").last_error.as_deref().unwrap().contains("nightsky.log: at most 20 a second"));
    rig.deliver(Event::Command { to: "tester".into(), name: "send".into(), input: None });
    assert!(rig.running("tester").last_error.as_deref().unwrap().contains("sent too much in a second"));
    assert!(rig.said().len() < 200);
}

#[test]
fn wait_is_for_commands_only() {
    let mut rig = rig();
    let source = r##"
        nightsky.on("command", function(c)
            if c.name == "own" then
                local ok, err = coroutine.resume(coroutine.create(function() nightsky.wait(20) end))
                nightsky.notify("own", tostring(ok) .. " " .. tostring(err))
            elseif c.name == "yield" then
                coroutine.yield("not a wait")
            else
                nightsky.wait(20)
                nightsky.notify("waited")
            end
        end)
        nightsky.on("desktop", function() nightsky.wait(20) end)
    "##;
    rig.sync(vec![tester(&["island"], source)]);
    let command = |name: &str| Event::Command { to: "tester".into(), name: name.into(), input: None };
    rig.deliver(command("x"));
    assert!(rig.said().is_empty(), "it waits without holding the thread");
    rig.host.turn(Instant::now() + Duration::from_millis(30));
    assert_eq!(rig.said(), ["Tester · waited|"]);
    rig.deliver(Event::Desktop { index: 1, id: "a".into(), name: "a".into(), count: 1 });
    assert!(rig.running("tester").last_error.as_deref().unwrap().contains("nightsky.wait: only in a command"));
    rig.clear();
    rig.deliver(command("own"));
    assert!(rig.said()[0].contains("false") && rig.said()[0].contains("not in a coroutine of its own"), "{:?}", rig.said());
    rig.deliver(command("yield"));
    assert!(rig.running("tester").last_error.as_deref().unwrap().contains("can't yield, except through nightsky.wait"));
}

/// Two made-up mods: `waiter` waits in its command, `tester` hears desktops and ticks.
fn waiter_and_tester(wait_ms: u32) -> Vec<Wanted> {
    let waiter = format!(
        "nightsky.on('command', function() nightsky.notify('before') nightsky.wait({wait_ms}) nightsky.notify('after') end) nightsky.on('stop', function(s) nightsky.log('stop ' .. s.reason) end)"
    );
    let other = "nightsky.on('desktop', function(d) nightsky.notify('desktop', d.name) end) nightsky.every(250, function() nightsky.notify('tick') end)";
    vec![wanted(&manifest("waiter", &["island"], ""), "waiter", &waiter, &["island"], ""), tester(&["island"], other)]
}

fn wait_for_it() -> Event {
    Event::Command { to: "waiter".into(), name: "go".into(), input: None }
}

#[test]
fn a_mod_waiting_in_a_command_never_holds_up_another() {
    let mut rig = rig();
    rig.sync(waiter_and_tester(2000));
    let started = Instant::now();
    rig.deliver(wait_for_it());
    assert_eq!(rig.said(), ["Tester · before|"]);
    assert_eq!(rig.running("waiter").st.timers.borrow().len(), 1, "a waiting command counts as one of its timers");
    // While it waits, the other mod's event and timer are handled.
    rig.deliver(Event::Desktop { index: 2, id: "b".into(), name: "Made-up desk".into(), count: 2 });
    rig.host.turn(Instant::now() + Duration::from_millis(300));
    assert_eq!(rig.said(), ["Tester · before|", "Tester · desktop|Made-up desk", "Tester · tick|"]);
    assert!(started.elapsed() < Duration::from_millis(1000), "nothing slept: {:?}", started.elapsed());
    // Its time up, it goes on from where it waited.
    rig.host.turn(Instant::now() + Duration::from_millis(2100));
    assert_eq!(rig.said().iter().filter(|s| *s == "Tester · after|").count(), 1, "{:?}", rig.said());
    assert!(rig.running("waiter").st.timers.borrow().is_empty());
    assert!(rig.running("waiter").last_error.is_none());
}

#[test]
fn a_wait_ends_at_five_seconds_and_never_past_its_command() {
    let mut rig = rig();
    rig.sync(waiter_and_tester(9000));
    rig.deliver(wait_for_it());
    rig.host.turn(Instant::now() + Duration::from_millis(4900));
    assert!(!rig.said().iter().any(|s| s.ends_with("after|")));
    rig.host.turn(Instant::now() + Duration::from_millis(5100));
    assert!(rig.said().iter().any(|s| s.ends_with("after|")), "at most 5 s: {:?}", rig.said());
    // Locked past its deadline, a waiting command ends where it waited, without a strike.
    rig.clear();
    rig.deliver(wait_for_it());
    rig.host.job(Job::Event(Event::Lock));
    rig.host.job(Job::Event(Event::Unlock));
    rig.host.turn(Instant::now() + Duration::from_secs(11));
    assert!(!rig.said().iter().any(|s| s.ends_with("after|")));
    assert!(rig.running("waiter").st.timers.borrow().is_empty() && rig.running("waiter").strikes.is_empty());
}

#[test]
fn turning_a_mod_off_drops_its_waiting_command() {
    let mut rig = rig();
    rig.sync(waiter_and_tester(2000));
    rig.deliver(wait_for_it());
    let others = waiter_and_tester(2000).into_iter().filter(|w| w.manifest.id == "tester").collect();
    rig.sync(others);
    assert!(rig.host.running.iter().all(|r| r.id() != "waiter"));
    rig.host.turn(Instant::now() + Duration::from_secs(3));
    assert!(!rig.said().iter().any(|s| s.ends_with("after|")), "{:?}", rig.said());
}

#[test]
fn a_reload_never_resumes_the_old_mods_wait() {
    let mut rig = rig();
    rig.sync(waiter_and_tester(2000));
    rig.deliver(wait_for_it());
    // A saved change to its file: the mod starts again from the new source.
    let mut changed = waiter_and_tester(2000);
    changed[0] = wanted(&manifest("waiter", &["island"], ""), "waiter", "nightsky.on('command', function() nightsky.notify('new') end)", &["island"], "");
    rig.sync(changed);
    assert!(rig.running("waiter").st.timers.borrow().is_empty(), "the new one has no wait");
    rig.host.turn(Instant::now() + Duration::from_secs(3));
    assert!(!rig.said().iter().any(|s| s.ends_with("after|")), "{:?}", rig.said());
    rig.deliver(wait_for_it());
    assert_eq!(rig.said().last().unwrap(), "Tester · new|");
}

#[test]
fn the_store_keeps_values_across_starts_and_has_a_cap() {
    let mut rig = rig();
    let source = r##"
        local seen = nightsky.store.get("count") or 0
        nightsky.store.set("count", seen + 1)
        nightsky.store.set("list", { 1, 2, { deep = true } })
        nightsky.store.set("gone", "x")
        nightsky.store.set("gone", nil)
        local keys = nightsky.store.keys()
        table.sort(keys)
        nightsky.notify(tostring(seen), table.concat(keys, ","))
        assert(not pcall(nightsky.store.set, "f", print), "functions aren't kept")
        nightsky.on("command", function() nightsky.store.set("big", string.rep("x", 300 * 1024)) end)
    "##;
    rig.sync(vec![tester(&["island"], source)]);
    assert_eq!(rig.said(), ["Tester · 0|count,list"]);
    rig.deliver(Event::Command { to: "tester".into(), name: "x".into(), input: None });
    let error = rig.running("tester").last_error.clone().unwrap();
    assert!(error.contains("keeps at most 256 KB"), "{error}");
    // Off writes it; on again reads it.
    rig.sync(Vec::new());
    let file = rig.root.join("tester").join("store.json");
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(kept, json!({ "count": 1, "list": [1, 2, { "deep": true }] }), "the refused value wasn't kept");
    rig.clear();
    rig.sync(vec![tester(&["island"], source)]);
    assert_eq!(rig.said(), ["Tester · 1|count,list"]);
}

#[test]
fn require_reads_the_mods_own_files_only() {
    let mut rig = rig();
    let mut w = tester(
        &["island"],
        r##"
        local u = require("lib/util")
        local again = require("./lib/util.luau")
        nightsky.notify(tostring(u.n), tostring(u == again))
        for _, name in { "lib/a", "../outside", "C:/Windows/x", "lib/none" } do
            local ok, err = pcall(require, name)
            nightsky.notify(name, tostring(ok) .. " " .. tostring(err))
        end
    "##,
    );
    w.files = vec![("lib/a.luau".into(), "return require('lib/b')".into()), ("lib/b.luau".into(), "return require('lib/a')".into()), ("lib/util.luau".into(), "return { n = 2 }".into())];
    rig.sync(vec![w]);
    let said = rig.said();
    assert_eq!(said[0], "Tester · 2|true", "run once, kept");
    assert!(said[1].contains("false") && said[1].contains("requires itself"), "{}", said[1]);
    assert!(said[2].contains("require \"../outside\""), "{}", said[2]);
    assert!(said[3].contains("require \"C:/Windows/x\""), "{}", said[3]);
    assert!(said[4].contains("no lib/none.luau in the mod's folder"), "{}", said[4]);
}

// --- Functions by permission ---

#[test]
fn island_notices_chips_and_activities_say_whose_they_are() {
    let mut rig = rig();
    let source = r##"
        nightsky.chip("Saved", { icon = "check", tone = "good" })
        assert(not pcall(nightsky.chip, "x", { tone = "loud" }))
        assert(not pcall(nightsky.chip, "  "))
        nightsky.activity.start("build", { title = "Build", progress = 0.5, actions = { { label = "Stop", name = "stop" }, { label = "Log", open = "C:/log.txt" } } })
        nightsky.activity.update("build", { progress = 0.75 })
        nightsky.activity.finish("build", { ok = true })
        assert(not pcall(nightsky.activity.start, "x", { colour = "red" }))
    "##;
    rig.sync(vec![tester(&["island"], source)]);
    assert!(rig.host.failed.is_empty(), "{:?}", rig.posts());
    let posts = rig.posts();
    assert_eq!(posts[0], json!({ "op": "chip", "label": "Tester · Saved", "icon": "check", "tone": "good" }));
    assert_eq!(posts[1]["id"], "mod:tester:build");
    assert_eq!(posts[1]["do"], "set");
    let stop = posts[1]["actions"][0]["run"].as_str().unwrap();
    assert_eq!(stop, "mod:tester:@activity\nbuild\nstop", "a named button comes back to the mod");
    assert!(nightsky_engine::Action::parse(stop).is_ok(), "a button's action the app can run");
    assert_eq!(command_event(stop.trim_start_matches("mod:")), Some(Event::ActivityAction { to: "tester".into(), id: "build".into(), name: "stop".into() }));
    assert_eq!(posts[2]["do"], "set");
    assert_eq!(posts[3]["do"], "end");
}

#[test]
fn windows_are_read_and_controlled_within_their_rules() {
    let mut rig = rig();
    let source = r##"
        local list = nightsky.windows.list()
        nightsky.notify("list", #list .. " " .. list[2].exe .. " " .. list[2].desktop)
        nightsky.notify("focus", nightsky.focus().title)
        local function try(f, ...) local ok, why = f(...) nightsky.notify("did", tostring(ok) .. " " .. tostring(why)) end
        try(nightsky.windows.minimize, 42)
        try(nightsky.windows.move, 42, { x = 10, y = 20, w = 300, h = 200 })
        try(nightsky.windows.minimize, 66)
        try(nightsky.windows.activate, 66)
        try(nightsky.windows.close, 99)
        try(nightsky.windows.close, 12345)
        try(nightsky.windows.to_desktop, 7, 2)
        assert(not pcall(nightsky.windows.move, 42, { x = 1, y = 1, w = 0, h = 10 }))
        assert(not pcall(nightsky.windows.to_desktop, 42, 0))
        assert(not pcall(nightsky.windows.topmost, 42, "yes"))
        nightsky.on("command", function() for i = 1, 40 do nightsky.windows.topmost(42, true) end end)
    "##;
    rig.sync(vec![tester(&["island", "windows.read", "windows.control"], source)]);
    assert!(rig.host.failed.is_empty(), "{:?}", rig.posts());
    let said = rig.said();
    assert_eq!(&said[..2], ["Tester · list|3 mspaint.exe 1", "Tester · focus|notes.txt"]);
    assert_eq!(&said[2..], ["Tester · did|true nil", "Tester · did|true nil", "Tester · did|false admin window", "Tester · did|true nil", "Tester · did|false one of Project Night Sky's own windows", "Tester · did|false no such window", "Tester · did|true nil"]);
    let ops: Vec<Value> = rig.posts().into_iter().filter(|m| m["op"] == "mod_window").collect();
    assert_eq!(ops[0], json!({ "op": "mod_window", "do": "minimize", "id": 42 }));
    assert_eq!(ops[1], json!({ "op": "mod_window", "do": "move", "id": 42, "x": 10, "y": 20, "w": 300, "h": 200 }));
    assert_eq!(ops[2], json!({ "op": "mod_window", "do": "activate", "id": 66 }), "admin windows: activating works");
    assert_eq!(ops[3], json!({ "op": "mod_window", "do": "to_desktop", "id": 7, "index": 2 }));
    rig.deliver(Event::Command { to: "tester".into(), name: "x".into(), input: None });
    assert!(rig.running("tester").last_error.as_deref().unwrap().contains("at most 30 a second"));
}

#[test]
fn actions_need_the_permission_of_what_they_do() {
    let mut rig = rig();
    let source = r##"
        nightsky.run("desktop:next")
        for _, a in { "exec:calc", "keys:ctrl+c", "mod:other:go", "bogus:thing" } do
            local ok, err = pcall(nightsky.run, a)
            nightsky.notify(a, tostring(ok) .. " " .. tostring(err))
        end
        nightsky.run("mod:tester:again")
    "##;
    rig.sync(vec![tester(&["island", "actions"], source)]);
    assert!(rig.host.failed.is_empty(), "{:?}", rig.posts());
    let posts = rig.posts();
    assert_eq!(posts[0], json!({ "op": "run", "action": "desktop:next" }));
    let said = rig.said();
    assert!(said[0].contains("needs the programs permission"), "{}", said[0]);
    assert!(said[1].contains("needs the input.send permission"), "{}", said[1]);
    assert!(said[2].contains("can't run another mod's commands"), "{}", said[2]);
    assert!(said[3].contains("nightsky.run:") && said[3].contains("false"), "{}", said[3]);
    assert_eq!(posts.last().unwrap(), &json!({ "op": "run", "action": "mod:tester:again" }), "its own commands are fine");
    // With input.send and programs, keys and programs run.
    let mut rig = self::rig();
    rig.sync(vec![tester(&["actions", "programs", "input.send"], "nightsky.keys('ctrl+c') nightsky.text('hi') nightsky.run('exec:calc')")]);
    assert_eq!(rig.posts(), [json!({ "op": "run", "action": "keys:ctrl+c" }), json!({ "op": "run", "action": "text:hi" }), json!({ "op": "run", "action": "exec:calc" })]);
}

#[test]
fn media_says_what_plays() {
    let mut rig = rig();
    rig.sync(vec![tester(&["island", "media"], "local m = nightsky.media() nightsky.notify(m.title, m.artist .. ' ' .. tostring(m.playing) .. ' ' .. m.position .. '/' .. m.duration)")]);
    assert_eq!(rig.said(), ["Tester · Made-up Song|Nobody true 12/180"]);
    rig.world.lock().unwrap().media = None;
    rig.sync(vec![tester(&["island", "media"], "local m = nightsky.media() nightsky.notify('none', tostring(m.playing) .. m.title)")]);
    assert_eq!(rig.said()[1], "Tester · none|false");
}

#[test]
fn overlays_are_described_checked_and_drawn_by_nightsky() {
    let mut rig = rig();
    let source = r##"
        local o = nightsky.overlay.new({ anchor = "top-right", margin = 16, w = 240, h = 60, monitor = "focus", clickable = true })
        o:rect({ x = 0, y = 0, w = 240, h = 60, radius = 12, fill = "surface", stroke = "line", width = 1 })
        o:text({ x = 16, y = 18, text = "Build passed", size = 14, weight = "semibold", colour = "ink" })
        o:icon({ x = 200, y = 18, name = "check", size = 20, colour = "good" })
        o:line({ x1 = 16, y1 = 48, x2 = 224, y2 = 48, colour = "#FFFFFF40" })
        o:ring({ x = 30, y = 30, radius = 10, value = 0.25 })
        o:region({ name = "ok", x = 0, y = 0, w = 240, h = 60 })
        o:present()
        o:opacity(0.5)
        local w, h = o:size()
        nightsky.notify("size", w .. "x" .. h)
        for _, bad in { { fill = "plaid", x = 0, y = 0, w = 1, h = 1 }, { x = 0, y = 0, w = 1, h = 1 }, { x = 0, y = 0, w = 1, h = 1, fill = "ink", blur = 3 } } do
            local ok, err = pcall(o.rect, o, bad)
            nightsky.notify("bad", tostring(err))
        end
        local over = nightsky.overlay.new({ window = 42, inset = 10 })
        local ww, wh = over:size()
        nightsky.notify("window", ww .. "x" .. wh)
        assert(not pcall(over.region, over, { name = "x", x = 0, y = 0, w = 1, h = 1 }), "not clickable")
        assert(not pcall(nightsky.overlay.new, { window = 99 }), "not over Project Night Sky")
        assert(not pcall(nightsky.overlay.new, { window = 12345 }), "not over nothing")
        nightsky.overlay.new({ x = 0, y = 0, w = 10, h = 10 })
        nightsky.overlay.new({ x = 0, y = 0, w = 10, h = 10 })
        local ok, err = pcall(nightsky.overlay.new, { x = 0, y = 0, w = 10, h = 10 })
        nightsky.notify("fifth", tostring(err))
        over:close()
        assert(not pcall(over.present, over), "closed")
        nightsky.on("command", function() for i = 1, 40 do o:present() end end)
    "##;
    rig.sync(vec![tester(&["island", "overlay"], source)]);
    assert!(rig.host.failed.is_empty(), "{:?}", rig.posts());
    let said = rig.said();
    assert_eq!(said[0], "Tester · size|240x60");
    assert!(said[1].contains("isn't a colour"), "{}", said[1]);
    assert!(said[2].contains("needs a fill, a stroke or both"), "{}", said[2]);
    assert!(said[3].contains("blur"), "{}", said[3]);
    assert_eq!(said[4], "Tester · window|780x580", "the window's frame less the inset");
    assert!(said[5].contains("at most 4 overlays"), "{}", said[5]);
    let drawn = rig.drawn();
    let key = ("tester".to_string(), 1);
    assert!(matches!(&drawn[0], overlay::Order::Open { key: k, spec } if *k == key && spec.clickable && matches!(spec.place, overlay::Place::Anchored { anchor: overlay::Anchor::TopRight, screen: overlay::Screen::Focus, .. })));
    let overlay::Order::Present { shapes, regions, .. } = &drawn[1] else { panic!("{drawn:?}") };
    assert_eq!(shapes.len(), 5);
    assert_eq!(regions[0].name, "ok");
    assert_eq!(drawn[2], overlay::Order::Opacity { key: key.clone(), opacity: 0.5 });
    assert!(drawn.contains(&overlay::Order::Close { key: ("tester".to_string(), 2) }));
    rig.deliver(Event::Command { to: "tester".into(), name: "x".into(), input: None });
    assert!(rig.running("tester").last_error.as_deref().unwrap().contains("at most 30 presents a second"));
    // A mod that stops takes its overlays with it.
    rig.sync(Vec::new());
    assert_eq!(rig.drawn().last().unwrap(), &overlay::Order::CloseAll { id: "tester".into() });
}

#[test]
fn glass_is_only_for_apps_the_user_listed_and_ends_with_the_mod() {
    let mut rig = rig();
    let toml = manifest("tester", &["island", "glass"], "[[settings]]\nkey = \"apps\"\ntype = \"app_list\"\nlabel = \"Apps\"\ndefault = [\"notepad.exe\", \"mspaint.exe\"]\n");
    let source = r##"
        local function try(name, f, ...)
            local ok, a, b = pcall(f, ...)
            nightsky.notify(name, tostring(ok) .. " " .. tostring(a) .. " " .. tostring(b))
        end
        try("backdrop", nightsky.glass.backdrop, "Notepad.exe", { kind = "acrylic", dark_title = true, corners = "round", border = "none" })
        try("unlisted", nightsky.glass.backdrop, "calc.exe", { kind = "mica" })
        try("plaid", nightsky.glass.backdrop, "notepad.exe", { kind = "plaid" })
        try("tint", nightsky.glass.backdrop, "notepad.exe", { tint = "#000000" })
        try("recipe", nightsky.glass.recipe, "notepad.exe", "alpha-text")
        try("no inside", nightsky.glass.recipe, "mspaint.exe", "alpha-text")
        try("bogus", nightsky.glass.recipe, "notepad.exe", "shaders")
        try("clear", nightsky.glass.clear, "mspaint.exe")
    "##;
    rig.sync(vec![wanted(&toml, "tester", source, &["island", "glass"], "")]);
    assert!(rig.host.failed.is_empty(), "{:?}", rig.posts());
    let said = rig.said();
    assert_eq!(said[0], "Tester · backdrop|true true nil");
    assert!(said[1].contains("calc.exe isn't in one of this mod's app lists"), "{}", said[1]);
    assert!(said[2].contains("no kind \"plaid\""), "{}", said[2]);
    assert!(said[3].contains("no option \"tint\""), "{}", said[3]);
    assert_eq!(said[4], "Tester · recipe|true true nil");
    assert!(said[5].contains("false the inside layer is off for mspaint.exe"), "{}", said[5]);
    assert!(said[6].contains("no recipe \"shaders\""), "{}", said[6]);
    let glass: Vec<Value> = rig.posts().into_iter().filter(|m| m["op"] == "mod_glass").collect();
    assert_eq!(glass[0], json!({ "op": "mod_glass", "do": "backdrop", "app": "notepad.exe", "rule": { "backdrop": "acrylic", "dark": "on", "corners": "round", "border": "none" } }));
    assert_eq!(glass[1], json!({ "op": "mod_glass", "do": "recipe", "app": "notepad.exe", "recipe": "alpha-text" }));
    assert_eq!(glass.len(), 2, "clearing an app never asked about says nothing");
    // The rule's words are Glass's own: the app takes them as they are.
    assert!(serde_json::from_value::<nightsky_engine::glass::GlassRule>(glass[0]["rule"].clone()).is_ok());
    // Glass off: asked, not done.
    rig.host.sync(vec![wanted(&toml, "tester", source, &["island", "glass"], "")], Context::default());
    // Off: everything it asked for goes.
    rig.clear();
    rig.sync(Vec::new());
    assert_eq!(rig.posts(), [json!({ "op": "mod_glass", "do": "clear_all" })]);
}

// --- Budgets ---

#[test]
fn a_mod_using_too_much_of_the_processor_is_paused_then_goes_on() {
    let mut rig = rig();
    let source = "nightsky.on('command', function() local t = os.clock() while os.clock() - t < 0.4 do end nightsky.notify('done') end)";
    rig.sync(vec![tester(&["island"], source)]);
    for _ in 0..3 {
        rig.host.deliver(Event::Command { to: "tester".into(), name: "x".into(), input: None }, 0);
    }
    rig.host.turn(Instant::now());
    assert_eq!(rig.said().len(), 3, "each ran in its budget");
    assert!(rig.running("tester").busy(Instant::now()), "1.2 s of 5 is more than its share");
    assert_eq!(rig.host.status.lock().unwrap()["mods"][0]["state"], "busy");
    rig.host.deliver(Event::Command { to: "tester".into(), name: "x".into(), input: None }, 0);
    rig.host.turn(Instant::now());
    assert_eq!(rig.said().len(), 3, "paused: it waits");
    assert_eq!(rig.running("tester").queue.len(), 1);
    assert!(rig.host.next_due().is_some(), "the thread wakes when the pause ends");
    rig.host.running[0].busy_until = Some(Instant::now());
    rig.host.turn(Instant::now());
    assert_eq!(rig.said().len(), 4, "then goes on");
    assert!(rig.running("tester").strikes.is_empty(), "busy isn't an error");
}

#[test]
fn one_mods_mistakes_never_reach_another() {
    let mut rig = rig();
    let bad = tester(&["windows.read"], "nightsky.on('focus', function() error('boom') end)");
    let good = wanted(&manifest("good", &["island", "windows.read"], ""), "good", "nightsky.on('focus', function(w) nightsky.notify('saw', w.exe) end)", &["island", "windows.read"], "");
    rig.sync(vec![bad, good]);
    for _ in 0..6 {
        rig.deliver(Event::Focus(front("a.exe", "")));
    }
    assert!(rig.running("tester").stopped.is_some());
    assert!(rig.running("good").stopped.is_none());
    assert_eq!(rig.said().iter().filter(|s| s.contains("saw|a.exe")).count(), 6);
}
