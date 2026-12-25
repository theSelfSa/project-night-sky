//! Project Night Sky's Quick Look: Space on a file selected in Explorer or on the
//! desktop shows what's in it, growing out of its icon.
//!
//! In a process of its own, as it opens other people's files with Windows'
//! codecs and asks the shell for thumbnails: whatever goes wrong there never
//! touches the background app. That one starts this while Explorer is in
//! use, and talks with it in lines of JSON on its input and output; when its
//! input closes, it ends.
//!
//! In: `{"do":"look"}` (opens, or closes), `{"do":"close"}`,
//! `{"do":"step","by":1}`, `{"do":"scroll","by":1}`, `{"do":"style",…}`.
//! Out: `{"said":"open","ms":n}`, `{"said":"closed"}`.
//!
//! Night Sky Files starts one of its own, and says itself what to show and where
//! that is on the screen: `{"do":"show","path":…,"name":…,"folder":false,
//! "at":[left,top,right,bottom]}`, and `{"do":"close","at":[…]}`. Explorer
//! isn't asked then.

#![windows_subsystem = "windows"]

mod code;
mod kind;
mod md;
mod page;
mod pdf;
mod shell;
mod stage;
mod table;

use std::io::{BufRead, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use windows::Win32::Foundation::{HANDLE, RECT};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT};

use page::{Item, Page, Room};
use nightsky_paint as paint;
use paint::{Gpu, Look};
use shell::{Ask, Picked, Told};
use stage::{Phase, Stage};

/// A page that takes longer than this opens as a card first.
const SOON: Duration = Duration::from_millis(60);
/// With a preview open already, the next has a little longer.
const NEXT: Duration = Duration::from_millis(180);
/// With an arrow key held down the items go by faster than this: only the one
/// it stops at is read.
const PASSING: Duration = Duration::from_millis(90);
/// Explorer has this long to say where the item is as the preview closes.
const WHERE: Duration = Duration::from_millis(60);

pub enum Event {
    Line(Value),
    Shell(Told),
    Page(u64, Page),
    Icon(u64, Vec<u8>, u32, u32),
    /// A page has more to show.
    Redraw(u64),
    /// The background app is gone.
    Gone,
}

/// An event a thread waits on, and others set.
#[derive(Clone, Copy)]
struct Bell(HANDLE);

// SAFETY: an event can be set from any thread, and lives as long as the program.
unsafe impl Send for Bell {}
// SAFETY: as above.
unsafe impl Sync for Bell {}

impl Bell {
    fn new() -> Bell {
        // SAFETY: an event of our own, never closed.
        Bell(unsafe { CreateEventW(None, false, false, None) }.unwrap_or_default())
    }
    fn ring(self) {
        shell::set(self.0);
    }
}

/// A preview being made.
struct Coming {
    item: Item,
    at: Option<RECT>,
    area: RECT,
    room: Room,
    since: Instant,
    /// It's been shown, if only as a card.
    shown: bool,
}

struct Quick {
    gpu: Gpu,
    stage: Stage,
    look: Look,
    asks: Sender<Ask>,
    wake: Bell,
    events: Sender<Event>,
    bell: Bell,
    /// The number of the item shown, and what tells its threads to leave off.
    id: u64,
    stop: Arc<AtomicBool>,
    coming: Option<Coming>,
    /// When Space was pressed, until something shows.
    pressed: Option<Instant>,
    /// Closing, and waiting to hear where to.
    closing: Option<Instant>,
}

fn say(v: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}").and_then(|()| out.flush());
}

impl Quick {
    fn ask(&self, a: Ask) {
        let _ = self.asks.send(a);
        self.wake.ring();
    }

    fn line(&mut self, v: &Value) {
        match v["do"].as_str().unwrap_or_default() {
            "look" if self.stage.phase == Phase::Open && self.closing.is_none() => self.close(true),
            // Pressed again before anything showed: never mind.
            "look" if self.pressed.is_some() => self.close(false),
            "look" => {
                self.closing = None;
                self.pressed = Some(Instant::now());
                self.ask(Ask::Look);
            }
            "show" => {
                self.closing = None;
                if self.stage.phase != Phase::Open {
                    self.pressed = Some(Instant::now());
                }
                let text = |name: &str| v[name].as_str().unwrap_or_default().to_string();
                self.picked(Picked { item: Item { path: text("path"), name: text("name"), folder: v["folder"].as_bool().unwrap_or(false) }, at: place(&v["at"]) });
            }
            // Told where it goes back to, or that it's nowhere.
            "close" if v.get("at").is_some() => {
                let open = self.stage.phase == Phase::Open;
                self.close(false);
                if let (true, Some(at)) = (open && !self.look.calm, place(&v["at"])) {
                    self.stage.close(Some(at), false);
                }
            }
            "close" => self.close(true),
            "step" if self.stage.phase == Phase::Open => self.ask(Ask::Step(v["by"].as_i64().unwrap_or(1) as i32)),
            "scroll" => self.stage.scroll(0.0, v["by"].as_f64().unwrap_or(1.0) as f32),
            "style" => {
                self.look.read(v);
                self.stage.set_look(&self.look);
            }
            _ => {}
        }
    }

    /// Closes the preview, into its item when `home`.
    fn close(&mut self, home: bool) {
        self.pressed = None;
        self.stop.store(true, Ordering::Release);
        self.coming = None;
        self.id += 1;
        if self.stage.phase != Phase::Open || self.closing.is_some() {
            self.ask(Ask::Rest);
            return;
        }
        say(&json!({ "said": "closed" }));
        if home && !self.look.calm {
            self.closing = Some(Instant::now());
            self.ask(Ask::Where);
        } else {
            self.ask(Ask::Rest);
            self.stage.close(None, true);
        }
        self.stage.wake();
    }

    fn told(&mut self, t: Told) {
        match t {
            Told::Where(at) => {
                if self.closing.take().is_some() {
                    self.stage.close(at, at.is_none());
                }
            }
            Told::Left | Told::Picked(None) => {
                if self.closing.is_none() {
                    self.close(false);
                }
            }
            Told::Picked(Some(p)) if self.closing.is_none() && (self.pressed.is_some() || self.stage.phase == Phase::Open) => self.picked(p),
            Told::Picked(_) => {}
        }
    }

    /// An item is selected: its page and its picture are made, each on a
    /// thread of its own.
    fn picked(&mut self, p: Picked) {
        if let Some(c) = self.coming.as_mut().filter(|c| c.item == p.item) {
            c.at = p.at;
            if self.stage.phase == Phase::Open {
                return;
            }
        }
        self.stop.store(true, Ordering::Release);
        self.stop = Arc::new(AtomicBool::new(false));
        self.id += 1;
        let id = self.id;
        let passing = self.stage.phase == Phase::Open && self.coming.as_ref().is_some_and(|c| c.since.elapsed() < PASSING);
        let (area, room) = stage::screen(p.at);
        self.stage.no_icon();
        let redraw: page::Redraw = {
            let (events, bell) = (self.events.clone(), self.bell);
            let events = std::sync::Mutex::new(events);
            Arc::new(move || {
                let _ = events.lock().unwrap_or_else(|p| p.into_inner()).send(Event::Redraw(id));
                bell.ring();
            })
        };
        let (gpu, look, item, stop, events, bell) = (self.gpu.clone(), self.look.clone(), p.item.clone(), self.stop.clone(), self.events.clone(), self.bell);
        let _ = std::thread::Builder::new().name("nightsky-look-page".into()).spawn(move || {
            if passing {
                std::thread::sleep(PASSING / 2);
            }
            if stop.load(Ordering::Relaxed) {
                return;
            }
            page::load(&gpu, &look, &item, room, &stop, redraw, &|page| {
                let _ = events.send(Event::Page(id, page));
                bell.ring();
            });
        });
        let (item, stop, events, bell) = (p.item.clone(), self.stop.clone(), self.events.clone(), self.bell);
        let _ = std::thread::Builder::new().name("nightsky-look-icon".into()).spawn(move || {
            if passing {
                std::thread::sleep(PASSING / 2);
            }
            if stop.load(Ordering::Relaxed) {
                return;
            }
            if let Some((pixels, w, h)) = icon(&item).filter(|_| !stop.load(Ordering::Relaxed)) {
                let _ = events.send(Event::Icon(id, pixels, w, h));
                bell.ring();
            }
        });
        self.coming = Some(Coming { item: p.item, at: p.at, area, room, since: Instant::now(), shown: false });
    }

    fn show(&mut self, page: Page) {
        let Some(c) = self.coming.as_mut() else { return };
        c.shown = true;
        let was = self.stage.phase;
        if was == Phase::Closed {
            self.stage.wake();
        }
        let shown = self.stage.show(page, c.area, c.room.scale, c.at);
        if shown.is_err() {
            // The graphics device went (a driver update, another card): a new
            // process has a new one.
            say(&json!({ "said": "closed" }));
            std::process::exit(3);
        }
        if let Some(t) = self.pressed.take() {
            say(&json!({ "said": "open", "ms": t.elapsed().as_millis() as u64 }));
        }
    }

    fn heard(&mut self, e: Event) {
        match e {
            Event::Line(v) => self.line(&v),
            Event::Shell(t) => self.told(t),
            Event::Page(id, page) if id == self.id => self.show(page),
            Event::Icon(id, pixels, w, h) if id == self.id => {
                let _ = self.stage.set_icon(&pixels, w, h);
            }
            Event::Redraw(id) if id == self.id => self.stage.redraw(),
            Event::Page(..) | Event::Icon(..) | Event::Redraw(_) => {}
            Event::Gone => std::process::exit(0),
        }
    }

    /// What's due by now, and how long until something is.
    fn due(&mut self) -> Option<Duration> {
        if let Some(t) = self.closing {
            let left = WHERE.saturating_sub(t.elapsed());
            if !left.is_zero() {
                return Some(left);
            }
            self.closing = None;
            self.stage.close(None, true);
        }
        let c = self.coming.as_ref().filter(|c| !c.shown)?;
        let left = if self.stage.phase == Phase::Open { NEXT } else { SOON }.saturating_sub(c.since.elapsed());
        if left.is_zero() {
            let name = c.item.name.clone();
            self.show(page::waiting(&name));
            return None;
        }
        Some(left)
    }
}

/// A place on the screen, as a line gives it.
fn place(v: &Value) -> Option<RECT> {
    let n = |i: usize| v[i].as_i64().map(|n| n as i32);
    Some(RECT { left: n(0)?, top: n(1)?, right: n(2)?, bottom: n(3)? }).filter(|r| r.right > r.left && r.bottom > r.top)
}

/// The item's picture as Explorer shows it.
fn icon(item: &Item) -> Option<(Vec<u8>, u32, u32)> {
    use std::os::windows::fs::MetadataExt;
    if item.path.is_empty() {
        return None;
    }
    let _com = page::Com::new(true);
    let away = std::fs::metadata(&item.path).is_ok_and(|m| page::online_only(m.file_attributes()));
    nightsky_win::thumbs::load_as(&item.path, 256, away)
}

fn main() {
    // SAFETY: set once, before any window is made.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let (events, heard) = channel::<Event>();
    let bell = Bell::new();
    {
        let events = events.clone();
        let _ = std::thread::Builder::new().name("nightsky-look-listen".into()).spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str(&line) {
                    let _ = events.send(Event::Line(v));
                    bell.ring();
                }
            }
            let _ = events.send(Event::Gone);
            bell.ring();
        });
    }
    let Ok(gpu) = Gpu::new() else { std::process::exit(2) };
    let Ok(stage) = Stage::new(gpu.clone()) else { std::process::exit(2) };
    let (asks, asked) = channel::<Ask>();
    let wake = Bell::new();
    {
        let events = events.clone();
        let _ = std::thread::Builder::new().name("nightsky-look-shell".into()).spawn(move || {
            let wake = wake;
            shell::run(&asked, wake.0, &events, &|| bell.ring());
        });
    }
    let mut quick = Quick { gpu, stage, look: Look::default(), asks, wake, events, bell, id: 0, stop: Arc::default(), coming: None, pressed: None, closing: None };
    run(&mut quick, &heard);
}

fn run(quick: &mut Quick, heard: &Receiver<Event>) {
    loop {
        while let Ok(e) = heard.try_recv() {
            quick.heard(e);
        }
        // SAFETY: this thread's own messages.
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        let rests = !quick.stage.moving();
        quick.stage.wheel();
        let left = quick.due();
        if quick.stage.moving() {
            if rests {
                quick.stage.wake();
            }
            quick.stage.tick();
            // SAFETY: waits for the compositor to take the frame.
            let _ = unsafe { DwmFlush() };
            continue;
        }
        // At rest nothing runs: it sleeps until it's told something.
        let wait = left.map_or(u32::MAX, |d| d.as_millis() as u32 + 1);
        // SAFETY: waits for our own event or a message.
        unsafe { MsgWaitForMultipleObjectsEx(Some(&[quick.bell.0]), wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
    }
}
