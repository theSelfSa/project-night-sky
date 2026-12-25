//! What the dial does right now: picks the context for the window in front,
//! turns presses into actions through intents, and runs the wheels.
//!
//! Rules:
//! - Keys act on press, never on release, and never wait for a second tap.
//! - A wheel key opens its wheel at once, on Cancel. Turning moves the highlight
//!   round the items and back to Cancel; releasing runs it (Cancel runs nothing).
//!   Released without turning: a short press keeps the wheel open until a knob
//!   click, a long one closes it.
//! - A wheel item that turns something (zoom, speed) makes the knob that
//!   control until a click or a few idle seconds.
//! - Sound never changes: the knob turns volume and its click plays / pauses
//!   in every context.

#[path = "places.rs"]
mod places;

use std::collections::HashMap;

use nightsky_protocol::Control;

pub use places::Place;

use crate::action::{Action, SwitchOp, WindowOp};
use crate::typing::{self, Memory, Press, Typing, TypingView};
use crate::config::{App, Binding, Config, Context, Item, KeyId, Knob, Layout, Target, When};

/// The window in front, as the daemon sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Focus {
    /// The window's handle: two windows of one app are two places to type.
    pub window: isize,
    /// Executable file name, e.g. `Code.exe`.
    pub exe: String,
    pub title: String,
    /// Page address when the browser extension reports one.
    pub url: String,
    /// The window plays media now (Some(Music) when Windows says it is music).
    pub playing: Option<Context>,
    /// A full-screen game.
    pub game: bool,
    /// The program's own name (Snipping Tool, Zen Browser), for the App
    /// wheel's title when no app entry names it.
    pub program: String,
    /// The window's class (a browser's pop-out is `MozillaDialogClass`).
    pub class: String,
    /// A browser's pop-out window: `video` or `page` (empty when it isn't one).
    pub pop_out: String,
    /// The views on now: `fullscreen`, `pip` (a video popped out of this
    /// browser), and from the browser bridge `theater`, `mini`.
    pub views: Vec<String>,
    /// What plays here is a live stream (no speed, no seeking ahead).
    pub live: bool,
}

/// How a knob turn reads on the island.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnKind {
    Volume,
    Scrub,
    Scroll,
    Adjust,
    Other,
}

/// One wheel item as the island draws it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct WheelItem {
    pub label: String,
    pub icon: String,
    pub enabled: bool,
    /// A second line in a rotating ring ("Steam", "70%").
    pub detail: String,
    /// A picture for it: a file path or `shell:` name the island loads.
    pub art: Option<String>,
    /// Marked as on now (the app is open, the device in use).
    pub active: bool,
    /// A place with nothing in it: it isn't drawn, and the others stay put.
    pub empty: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct WheelView {
    pub title: String,
    pub items: Vec<WheelItem>,
    /// The highlighted item; `None` is Cancel.
    pub index: Option<usize>,
    /// Open until a knob click (it was tapped open).
    pub sticky: bool,
    /// A ring that turns under a fixed marker (lists of any length), instead
    /// of a highlight moving round fixed items.
    pub rotating: bool,
    /// Typing, drawn on the wheel's disc instead of items.
    pub typing: Option<Box<TypingView>>,
    /// How long it stays open without a turn or click (ms); `None` while
    /// its key is held, which keeps it open.
    pub closes_in: Option<u64>,
    /// Opened by a hand with a pointer: its window takes clicks and scrolling
    /// while it's up, and the pointer aims at its items.
    pub pointer: bool,
}

/// One thing in a rotating ring, as the daemon found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListEntry {
    pub label: String,
    pub detail: String,
    pub icon: String,
    pub art: Option<String>,
    pub active: bool,
    /// What choosing it does: an action, or a turn (the knob then adjusts it).
    pub target: Target,
}

/// What the daemon should do or show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Run(Action),
    /// A key or wheel item ran: name it on the island.
    Did { label: String, icon: String },
    /// The knob turned something.
    Turned { label: String, icon: String, kind: TurnKind, right: bool },
    /// A control or item that this app cannot do.
    Unavailable { label: String },
    /// Something that can't be done now, and why (Speed on a live stream).
    NotNow { label: String, reason: String },
    Wheel(WheelView),
    WheelClosed,
    /// The wheel closed because an item was chosen (comes with `WheelClosed`).
    WheelChose,
    /// The place chosen on a wheel from [`Engine::open_places`].
    Placed(usize),
    /// A rotating ring was chosen: the daemon finds its items and calls
    /// [`Engine::open_list`].
    ListWanted { name: String, title: String },
    /// The knob now adjusts this until a click or idle time; `action` is what
    /// a turn to the right runs (it says what is adjusted, whatever its name).
    Adjusting { label: String, icon: String, action: Action },
    AdjustClosed,
    /// Waiting for a knob click to confirm, for this long.
    Confirm { label: String, icon: String, ms: u64 },
    ConfirmClosed,
    ContextChanged { context: Context, name: String, app: Option<String> },
    /// Pause Project Night Sky and hand the dial back to its stored shortcuts.
    HandBack,
}

impl Effect {
    /// This effect for the trace, which other programs can read: never what
    /// was typed, nor what an item on a wheel says beside its name (an
    /// activity's words, a window's title).
    pub fn traced(&self) -> String {
        match self {
            Effect::Run(action) => format!("{:?}", Effect::Run(action.without_text())),
            Effect::Wheel(view) if view.typing.is_some() => "Wheel(typing)".to_string(),
            Effect::Wheel(view) => {
                let mut view = view.clone();
                view.items.iter_mut().for_each(|i| i.detail.clear());
                format!("{:?}", Effect::Wheel(view))
            }
            other => format!("{other:?}"),
        }
    }
}

/// What a control resolves to for the app in front.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub target: Target,
    pub label: String,
    pub icon: String,
    pub feel: u8,
    pub confirm: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ItemKind {
    Run(Action),
    Adjust(Action, Action, u8),
    Sub(String),
    List(String),
    Switch(Option<String>),
    Type(Option<Action>),
    /// The items that did not fit on the ring, as a rotating ring.
    More(Vec<Choice>),
    Unavailable,
    /// A place the app set, by its number, and one with nothing in it.
    Place(usize),
    Empty,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Choice {
    label: String,
    icon: String,
    kind: ItemKind,
    confirm: bool,
    detail: String,
    art: Option<String>,
    active: bool,
}

impl Choice {
    fn new(label: String, icon: String, kind: ItemKind, confirm: bool) -> Self {
        Self { label, icon, kind, confirm, detail: String::new(), art: None, active: false }
    }
}

/// A wheel ring holds this many items; a longer one keeps the rest behind More.
const RING_MAX: usize = 9;
/// A longer wheel keeps this many on its ring, four each side of Cancel,
/// with More between them at the bottom.
const RING_ITEMS: usize = 8;

struct OpenWheel {
    /// Which wheel it is, as it's named in `wheel:`; empty for a ring.
    name: String,
    title: String,
    /// What opened it. Only the dial can vanish mid-press.
    hand: Hand,
    items: Vec<Choice>,
    rotating: bool,
    /// Not tied to the app in front (the System wheel and its rings): it stays
    /// open when another window comes to the front.
    global: bool,
    index: Option<usize>,
    /// The key that opened it, while still held.
    held: Option<KeyId>,
    opened_by: Option<KeyId>,
    opened_at: u64,
    moved: bool,
    sticky: bool,
    deadline: u64,
    /// A live ring (layouts): turning applies the item under the marker at
    /// once, and Cancel does this to undo it.
    live: Option<Action>,
    /// The app's own places ([`Engine::open_places`]), and the one a flick
    /// can't take.
    places: bool,
    careful: Option<usize>,
    /// When the highlight last moved.
    lit_at: u64,
}

struct Adjust {
    label: String,
    icon: String,
    left: Action,
    right: Action,
    /// Press and turn does this instead (the pointer moves up and down).
    pressed: Option<(Action, Action)>,
    /// A click does this and keeps adjusting (the pointer clicks).
    click: Option<Action>,
    feel: u8,
    /// How long it waits for a turn before the knob goes back; `None` waits
    /// until a click, a key, a wheel or another window ends it.
    idle: Option<u64>,
    deadline: Option<u64>,
    /// Not tied to the window in front (the System wheel's things).
    global: bool,
    /// The window it was started in: a new tab or title there keeps it,
    /// another window ends it.
    window: isize,
}

struct Pending {
    label: String,
    icon: String,
    action: Action,
    deadline: u64,
}

/// The wheel of what the dial's keys do, for a hand that hasn't got them.
const KEYS_WHEEL: &str = "keys";

/// Degrees past the line between two stops the highlight stays where it is, so
/// a pointer resting on the line doesn't flicker between them.
const AIM_STICK: f32 = 5.0;

/// Clockwise from the top, as a wheel lays out its stops, in degrees.
fn bearing(dx: f32, dy: f32) -> f32 {
    (dy.atan2(dx).to_degrees() + 90.0).rem_euclid(360.0)
}

/// The stop a direction points at, of `slots` evenly round a wheel. Stop 0 is
/// Cancel, at the top. In screen coordinates: `dy` grows downwards.
pub fn slot_at(dx: f32, dy: f32, slots: usize) -> usize {
    let step = 360.0 / slots.max(1) as f32;
    (bearing(dx, dy) / step).round() as usize % slots.max(1)
}

/// The same, keeping to the stop it's on until it's clearly past its edge.
fn sticky_slot(dx: f32, dy: f32, slots: usize, current: usize) -> usize {
    let step = 360.0 / slots.max(1) as f32;
    let from_current = (bearing(dx, dy) - current as f32 * step + 180.0).rem_euclid(360.0) - 180.0;
    if from_current.abs() <= step / 2.0 + AIM_STICK { current } else { slot_at(dx, dy, slots) }
}

/// Which hand an event came from. A mouse or a keyboard is a dial without the
/// hardware: the same controls, minus what's about a device that can drop out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Hand {
    #[default]
    Dial,
    Mouse,
    Keyboard,
}

pub struct Engine {
    config: Config,
    focus: Focus,
    context: Context,
    app: Option<usize>,
    /// Who the event being handled came from.
    hand: Hand,
    wheel: Option<OpenWheel>,
    adjust: Option<Adjust>,
    confirm: Option<Pending>,
    /// The Alt+Tab switcher is open (Alt held) until this time without a
    /// turn, and the wheel that opens for the window you pick.
    switching: Option<(u64, Option<String>)>,
    /// Typing with the dial, and what it learned (held here while it is closed).
    typing: Option<Typing>,
    typing_memory: Memory,
    typing_memory_changed: bool,
    /// When typing last closed: a click just after belongs to it (a double click).
    typing_closed_at: Option<u64>,
    /// How fast the knob is turning now, for acceleration.
    spin: Option<Spin>,
    /// Click strength last reported through `take_feel_change`.
    feel: Option<u8>,
}

/// The knob's recent pace, for acceleration.
struct Spin {
    right: bool,
    /// When the last notch came.
    at: u64,
    /// Average time between notches (ms), from the second notch on.
    pace: Option<f32>,
    gain: f32,
}

/// Notches slower than this apart (on average) are an ordinary turn: no
/// acceleration. Measured on the dial: a normal turn comes 40 to 80 ms apart,
/// a spin under 30 ms.
const SPIN_SLOW_MS: f32 = 45.0;
/// At this pace or faster, notches move the most.
const SPIN_FAST_MS: f32 = 20.0;
/// The most a notch moves, in steps (volume: 3 × 2% = 6%).
const SPIN_MAX_GAIN: f32 = 3.0;
/// A longer gap than this starts a new turn at one step.
const SPIN_BREAK_MS: u64 = 150;

const CONFIRM_MS: u64 = 4000;
/// The focus timer starts this long after the last turn that set it.
const TIMER_START_MS: u64 = 3000;

impl Engine {
    pub fn new(config: Config) -> Self {
        let mut engine = Self {
            config,
            focus: Focus::default(),
            context: Context::Work,
            app: None,
            hand: Hand::default(),
            wheel: None,
            adjust: None,
            confirm: None,
            switching: None,
            typing: None,
            typing_memory: Memory::default(),
            typing_memory_changed: false,
            typing_closed_at: None,
            spin: None,
            feel: None,
        };
        let (context, app) = engine.select(&Focus::default());
        engine.context = context;
        engine.app = app;
        engine
    }

    /// Swaps in a reloaded configuration, keeping the current focus. A wheel,
    /// adjuster or confirm belongs to the old mapping and closes (and says so,
    /// for the island); typing carries on, its keys are its own.
    pub fn set_config(&mut self, config: Config) -> Vec<Effect> {
        let mut out = Vec::new();
        self.config = config;
        if self.wheel.take().is_some() {
            out.push(Effect::WheelClosed);
        }
        self.close_adjust_and_confirm(&mut out);
        self.spin = None;
        let (context, app) = self.select(&self.focus.clone());
        self.context = context;
        self.app = app;
        out
    }

    /// The dial went away, maybe mid-press: its key-ups will never come. A
    /// wheel held open closes without choosing; typing lets go of its holds.
    pub fn dial_lost(&mut self) -> Vec<Effect> {
        let mut out = Vec::new();
        if self.wheel.as_ref().is_some_and(|w| w.held.is_some() && w.hand == Hand::Dial) {
            self.wheel = None;
            out.push(Effect::WheelClosed);
        }
        if let Some(t) = self.typing.as_mut() {
            t.release_all();
        }
        out
    }

    /// Follows the window in front; reports a change of context or app, and
    /// closes what belonged to the window that was in front.
    pub fn set_focus(&mut self, focus: &Focus) -> Vec<Effect> {
        let mut out = Vec::new();
        let another_window = focus.window != self.focus.window;
        self.focus = focus.clone();
        let (context, app) = self.select(focus);
        // A dial function belongs to its window: a new tab there (which may
        // well change the app, YouTube to the browser) keeps it; another
        // window ends it. The System wheel's things carry on.
        if self.adjust.as_ref().is_some_and(|a| !a.global && a.window != focus.window) {
            self.adjust = None;
            out.push(Effect::AdjustClosed);
        }
        if (context, app) == (self.context, self.app) {
            // Typing knows only what it put into that window.
            if another_window && self.typing.is_some() {
                self.end_typing();
                out.push(Effect::WheelClosed);
            }
            return out;
        }
        let context_changed = context != self.context;
        self.spin = None;
        self.context = context;
        self.app = app;
        // An app's wheel belongs to what was in front; the System wheel's
        // things (arranging the window you just picked) carry on.
        if self.wheel.as_ref().is_some_and(|w| !w.global) {
            self.wheel = None;
            out.push(Effect::WheelClosed);
        }
        if self.confirm.take().is_some() {
            out.push(Effect::ConfirmClosed);
        }
        // Typing knows only what it put into the app that was in front.
        if self.typing.is_some() {
            self.end_typing();
            out.push(Effect::WheelClosed);
        }
        if context_changed {
            out.push(Effect::ContextChanged {
                context,
                name: self.layout().map(|l| l.name.clone()).unwrap_or_default(),
                app: self.app().map(|a| a.name.clone()),
            });
        }
        out
    }

    pub fn context(&self) -> Context {
        self.context
    }

    /// The matched app entry's name, or the context's when none matched.
    pub fn profile_name(&self) -> &str {
        match self.app() {
            Some(app) => &app.name,
            None => self.layout().map_or("", |l| l.name.as_str()),
        }
    }

    pub fn context_name(&self) -> &str {
        self.layout().map_or("", |l| l.name.as_str())
    }

    pub fn settings(&self) -> &crate::config::Settings {
        &self.config.settings
    }

    pub fn integrations(&self) -> &crate::config::Integrations {
        &self.config.integrations
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// The app entry a media-controls id belongs to (e.g. `app.exe`, Spotify).
    pub fn media_app(&self, media_id: &str) -> Option<&App> {
        let id = media_id.to_lowercase();
        self.config.apps.iter().find(|app| app.media_names().iter().any(|n| id.contains(n.as_str())))
    }

    /// Media-controls names of every app entry for this executable.
    pub fn media_names_for_exe(&self, exe: &str) -> Vec<String> {
        self.config
            .apps
            .iter()
            .filter(|a| a.matcher.exe.as_ref().is_some_and(|e| e.0.iter().any(|x| x.eq_ignore_ascii_case(exe))))
            .flat_map(App::media_names)
            .collect()
    }

    /// A browser title that names a known video or music site.
    pub fn known_site(&self, title: &str) -> bool {
        let title = title.to_lowercase();
        self.config.apps.iter().any(|a| {
            a.matcher.browser && a.matcher.title.as_ref().is_some_and(|t| t.0.iter().any(|t| title.contains(&t.to_lowercase())))
        })
    }

    pub fn is_browser(&self, exe: &str) -> bool {
        self.config.settings.browsers.iter().any(|b| b.eq_ignore_ascii_case(exe))
    }

    /// Media-controls names of the app in front.
    pub fn focused_media_names(&self) -> Vec<String> {
        self.app().map(App::media_names).unwrap_or_default()
    }

    /// Players that take Space.
    pub fn players(&self) -> Vec<crate::Player> {
        self.config
            .apps
            .iter()
            .filter(|a| a.space_pauses)
            .filter_map(|a| Some(crate::Player { name: a.name.clone(), exes: a.matcher.exe.as_ref()?.0.clone() }))
            .collect()
    }

    /// (down, up) actions of an app that keeps its own volume, by media id.
    pub fn own_volume(&self, media_id: &str) -> Option<(Action, Action)> {
        self.media_app(media_id).and_then(|a| a.own_volume.as_ref()).and_then(|i| match &i.target {
            Target::Turn(l, r) => Some((l.clone(), r.clone())),
            _ => None,
        })
    }

    /// Click strength the knob should have now, if it changed since last asked.
    pub fn take_feel_change(&mut self) -> Option<u8> {
        let now = if self.typing.is_some() {
            // Many keys to pass: a lighter click, still one you can count.
            180
        } else if self.wheel.is_some() || self.confirm.is_some() || self.switching.is_some() {
            255
        } else if let Some(a) = &self.adjust {
            a.feel
        } else {
            self.resolve_knob(Knob::Turn).map_or(255, |r| r.feel)
        };
        if self.feel == Some(now) {
            return None;
        }
        self.feel = Some(now);
        Some(now)
    }

    /// What every control does in `context` for the app in front (or for no
    /// app), for the settings app and the island's dial card.
    pub fn describe(&self, context: Context) -> Vec<(String, Resolved)> {
        let mut out = Vec::new();
        let app = if context == self.context { self.app() } else { None };
        let Some(layout) = self.config.layout(context) else { return out };
        for key in KeyId::ALL {
            if let Some(r) = layout.key(key).and_then(|i| self.resolve_item(i, layout, app)) {
                out.push((key.key().to_string(), r));
            }
        }
        for (knob, name) in [(Knob::Turn, "knob_turn"), (Knob::PressTurn, "knob_press_turn"), (Knob::Click, "knob_click")] {
            if let Some(r) = layout.knob(knob).and_then(|i| self.resolve_item(i, layout, app)) {
                out.push((name.to_string(), r));
            }
        }
        out
    }

    /// What the app in front's App wheel holds and its own intents, resolved:
    /// where the shortcut sheet finds the keys Project Night Sky knows of it.
    pub(crate) fn app_wheel_keys(&self) -> Vec<Resolved> {
        let (Some(layout), app) = (self.layout(), self.app()) else { return Vec::new() };
        let wheel = app.and_then(|a| a.wheel.as_ref()).unwrap_or(&layout.wheel);
        let mut out: Vec<Resolved> = wheel.iter().filter_map(|i| self.resolve_item(i, layout, app)).collect();
        // In one order: a map has none.
        let mut own: Vec<_> = app.map(|a| a.intents.iter().filter(|(_, i)| i.label.is_some()).collect()).unwrap_or_default();
        own.sort_by_key(|(name, _)| name.as_str());
        out.extend(own.into_iter().filter_map(|(_, i)| self.resolve_item(i, layout, app)));
        out
    }

    /// A key or button mapped straight to an item, going down or coming up.
    pub fn on_bound(&mut self, hand: Hand, item: &Item, pressed: bool, now: u64) -> Vec<Effect> {
        self.hand = hand;
        let mut out = Vec::new();
        // Typing is the dial's own.
        if self.typing.is_some() {
            return out;
        }
        if !pressed {
            self.key_up(KeyId::Bound, now, &mut out);
        } else if self.ready_for_key(KeyId::Bound, &mut out) {
            self.press_item(item, KeyId::Bound, now, &mut out);
        }
        out
    }

    /// Feeds one dial event (`now` in milliseconds from any monotonic clock).
    pub fn on_input(&mut self, control: Control, pressed: bool, now: u64) -> Vec<Effect> {
        self.on_input_from(Hand::Dial, control, pressed, now)
    }

    /// The same from any hand: a mouse or a keyboard drives the same controls.
    pub fn on_input_from(&mut self, hand: Hand, control: Control, pressed: bool, now: u64) -> Vec<Effect> {
        self.hand = hand;
        let mut out = Vec::new();
        match control {
            Control::KnobLeft | Control::KnobRight | Control::KnobPressLeft | Control::KnobPressRight => {
                let right = matches!(control, Control::KnobRight | Control::KnobPressRight);
                let pressed_turn = matches!(control, Control::KnobPressLeft | Control::KnobPressRight);
                self.notch(right, pressed_turn, now, &mut out);
            }
            // The knob press arrives as down + up together on release: act on the down.
            Control::KnobPress if pressed => self.click(now, &mut out),
            _ => {
                if let Some(key) = KeyId::from_control(control) {
                    if pressed {
                        self.key_down(key, now, &mut out);
                    } else {
                        self.key_up(key, now, &mut out);
                    }
                }
            }
        }
        out
    }

    /// Goes on to the next of the three wheels, which stays open.
    pub fn swap_wheel(&mut self, hand: Hand, now: u64) -> Vec<Effect> {
        let mut out = Vec::new();
        let Some(w) = self.wheel.take() else { return out };
        self.hand = hand;
        // The menu for what's selected isn't one of the three.
        if w.places {
            out.push(Effect::WheelClosed);
            return out;
        }
        let next = match w.name.as_str() {
            "system" => "app",
            "app" => KEYS_WHEEL,
            _ => "system",
        };
        self.open_wheel(next, None, now, &mut out);
        if self.wheel.is_none() {
            out.push(Effect::WheelClosed);
        }
        out
    }

    /// Whether this mapping opens a wheel here, so a button on it can wait to see
    /// if it's held. Anything else can act as soon as the button goes down.
    pub fn opens_wheel(&self, binding: &Binding) -> bool {
        let item = match binding {
            Binding::Control(control) => KeyId::from_control(*control).and_then(|key| self.layout()?.key(key)),
            Binding::Item(item) => Some(item),
        };
        let Some((item, layout)) = item.zip(self.layout()) else { return false };
        matches!(self.resolve_item(item, layout, self.app()).map(|r| r.target), Some(Target::Wheel(_) | Target::List(_)))
    }

    /// The hand the last event came from.
    pub fn hand(&self) -> Hand {
        self.hand
    }

    /// Whether something's open that another hand than the dial is driving, so
    /// its keys are wanted. They're free the rest of the time.
    pub fn modal(&self) -> bool {
        self.hand != Hand::Dial && (self.wheel.is_some() || self.adjust.is_some() || self.confirm.is_some() || self.switching.is_some())
    }

    /// Each key and button that does something now, and what: the app in front's
    /// own, then its context's, then the rest. Nothing mapped to `none` is here.
    pub fn bindings(&self) -> HashMap<String, Binding> {
        let controls = &self.config.controls;
        let mut map = controls.map.clone();
        if let Some(layout) = self.layout() {
            map.extend(layout.controls.clone());
        }
        if let Some(app) = self.app() {
            map.extend(app.controls.clone());
        }
        map.retain(|_, binding| !binding.is_none());
        map
    }

    /// Whether what a key does now is Project Night Sky's own default, not something you
    /// set: in the built-in map, not in your file's, and not one an app or a
    /// kind of app has (those are only ever yours).
    pub fn built_in_key(&self, name: &str) -> bool {
        let c = &self.config;
        c.controls.map.contains_key(name)
            && !c.own_keys.contains(name)
            && self.layout().is_none_or(|l| !l.controls.contains_key(name))
            && self.app().is_none_or(|a| !a.controls.contains_key(name))
    }

    /// Whether a wheel is up that the pointer can aim at.
    pub fn aiming(&self) -> bool {
        self.wheel.as_ref().is_some_and(|w| w.hand != Hand::Dial && !w.rotating)
    }

    /// The pointer has moved this far from where the wheel opened, in pixels.
    /// It points at what's in that direction, or at Cancel from the middle.
    pub fn aim(&mut self, dx: f32, dy: f32, now: u64) -> Vec<Effect> {
        let mut out = Vec::new();
        if !self.aiming() {
            return out;
        }
        let (flick, idle) = (self.config.settings.flick_px, self.config.settings.wheel_idle_ms);
        let Some(w) = self.wheel.as_mut() else { return out };
        if w.items.is_empty() {
            return out;
        }
        w.deadline = now + idle;
        let slots = w.items.len() + 1;
        let slot = if dx.hypot(dy) < flick { 0 } else { sticky_slot(dx, dy, slots, w.index.map_or(0, |i| i + 1)) };
        let index = slot.checked_sub(1).filter(|i| w.items[*i].kind != ItemKind::Empty);
        if index != w.index {
            w.index = index;
            self.wheel_moved(now, &mut out);
        }
        out
    }

    /// The highlight moved, by a notch or by the pointer.
    fn wheel_moved(&mut self, now: u64, out: &mut Vec<Effect>) {
        let idle = self.config.settings.wheel_idle_ms;
        let Some(w) = self.wheel.as_mut() else { return };
        w.moved = true;
        w.lit_at = now;
        w.deadline = now + if w.rotating { idle * 2 } else { idle };
        // A live ring tries the item on at once; Cancel undoes it.
        if let Some(undo) = &w.live {
            match w.index.map(|i| &w.items[i].kind) {
                Some(ItemKind::Run(action)) => out.push(Effect::Run(action.clone())),
                None => out.push(Effect::Run(undo.clone())),
                _ => {}
            }
        }
        out.extend(self.view(now).map(Effect::Wheel));
    }

    /// Closes what timed out and fires the panic exit.
    pub fn tick(&mut self, now: u64) -> Vec<Effect> {
        let mut out = Vec::new();
        if let Some(w) = &self.wheel {
            if w.hand == Hand::Dial && w.held.is_some() && !w.moved && now >= w.opened_at + self.config.settings.panic_hold_ms {
                self.wheel = None;
                out.push(Effect::WheelClosed);
                out.push(Effect::HandBack);
            } else if w.held.is_none() && now >= w.deadline {
                self.wheel = None;
                out.push(Effect::WheelClosed);
            }
        }
        if self.adjust.as_ref().and_then(|a| a.deadline).is_some_and(|d| now >= d) {
            self.adjust = None;
            out.push(Effect::AdjustClosed);
        }
        if self.confirm.as_ref().is_some_and(|c| now >= c.deadline) {
            self.confirm = None;
            out.push(Effect::ConfirmClosed);
        }
        // Left alone, the switcher takes the window in front (Alt is let go).
        if self.switching.as_ref().is_some_and(|(at, _)| now >= *at) {
            self.pick_switch(now, &mut out);
        }
        if self.typing.as_mut().is_some_and(|t| t.tick(now)) {
            self.typing_done(&mut out);
        }
        out
    }

    /// When [`Engine::tick`] next needs to run, if ever.
    pub fn next_deadline(&self) -> Option<u64> {
        let mut next: Option<u64> = None;
        let mut consider = |t: u64| next = Some(next.map_or(t, |n| n.min(t)));
        if let Some(w) = &self.wheel {
            if w.held.is_some() {
                if !w.moved && w.hand == Hand::Dial {
                    consider(w.opened_at + self.config.settings.panic_hold_ms);
                }
            } else {
                consider(w.deadline);
            }
        }
        if let Some(d) = self.adjust.as_ref().and_then(|a| a.deadline) {
            consider(d);
        }
        if let Some(c) = &self.confirm {
            consider(c.deadline);
        }
        if let Some((at, _)) = &self.switching {
            consider(*at);
        }
        if let Some(t) = &self.typing {
            consider(t.next_deadline());
        }
        next
    }

    /// Opens a rotating ring of what the daemon found for a
    /// [`Effect::ListWanted`]; nothing opens when it found nothing.
    pub fn open_list(&mut self, title: &str, entries: Vec<ListEntry>, now: u64) -> Vec<Effect> {
        self.open_live_list(title, entries, None, now)
    }

    /// A list whose items apply as soon as they come under the marker (window
    /// layouts); Cancel runs `undo`. A click keeps what is applied.
    pub fn open_live_list(&mut self, title: &str, entries: Vec<ListEntry>, undo: Option<Action>, now: u64) -> Vec<Effect> {
        let mut out = Vec::new();
        let choices = entries
            .into_iter()
            .map(|e| {
                let kind = match e.target {
                    Target::Action(Action::None) | Target::Intent(_) => ItemKind::Unavailable,
                    Target::Action(a) => ItemKind::Run(a),
                    Target::Turn(l, r) => {
                        let feel = crate::label::default_feel(&r);
                        ItemKind::Adjust(l, r, feel)
                    }
                    Target::Wheel(w) => ItemKind::Sub(w),
                    Target::List(l) => ItemKind::List(l),
                    Target::Switch(then) => ItemKind::Switch(then),
                    Target::Type(first) => ItemKind::Type(first),
                };
                Choice { label: e.label, icon: e.icon, kind, confirm: false, detail: e.detail, art: e.art, active: e.active }
            })
            .collect::<Vec<_>>();
        self.open_ring(title.to_string(), choices, true, now, &mut out);
        if let Some(w) = self.wheel.as_mut() {
            w.live = undo;
        }
        out
    }

    /// Starts typing (after `first`, such as opening the address bar, where
    /// the first word keeps its small letter).
    fn start_typing(&mut self, first: Option<Action>, now: u64, out: &mut Vec<Effect>) {
        let capital_first = first.is_none();
        if let Some(action) = first {
            out.push(Effect::Run(action));
        }
        self.typing = Some(Typing::new(std::mem::take(&mut self.typing_memory), capital_first, now));
        self.typing_done(out);
    }

    /// After typing took an input: what it sends to the app, and how it looks
    /// now, or that it closed.
    fn typing_done(&mut self, out: &mut Vec<Effect>) {
        let Some(t) = self.typing.as_mut() else { return };
        out.extend(t.take_actions().into_iter().map(Effect::Run));
        if t.closed() {
            self.end_typing();
            out.push(Effect::WheelClosed);
        } else {
            out.push(Effect::Wheel(WheelView { title: "Type".into(), sticky: true, typing: Some(Box::new(t.view())), ..Default::default() }));
        }
    }

    /// Typing is over: keeps what it learned.
    fn end_typing(&mut self) {
        if let Some(t) = self.typing.take() {
            let (memory, changed) = t.finish();
            self.typing_memory = memory;
            self.typing_memory_changed |= changed;
        }
    }

    /// The dial's keys while typing: the finger keys hold letters, digits or
    /// signs; the left thumb's upper key is Space, its lower one Delete.
    fn typing_press(key: KeyId) -> Press {
        match key {
            KeyId::TopLeft => Press::Group(0),
            KeyId::TopMiddle => Press::Group(1),
            KeyId::TopRight => Press::Group(2),
            KeyId::SideRightUpper => Press::Group(3),
            KeyId::SideRightLower => Press::Group(4),
            KeyId::SideLeftUpper | KeyId::Bound => Press::Space,
            KeyId::SideLeftLower => Press::Delete,
        }
    }

    /// What typing learned before (read when Project Night Sky starts, or an import put
    /// there). Typing that's open closes, and what it learned isn't kept.
    pub fn set_typing_memory(&mut self, memory: Memory) -> Vec<Effect> {
        let typing = self.typing.is_some();
        self.end_typing();
        self.typing_memory = memory;
        self.typing_memory_changed = false;
        if typing { vec![Effect::WheelClosed] } else { Vec::new() }
    }

    /// What typing learned, once after each time it changed.
    pub fn take_typing_memory(&mut self) -> Option<Memory> {
        (self.typing.is_none() && std::mem::take(&mut self.typing_memory_changed)).then(|| self.typing_memory.clone())
    }

    pub fn typing_open(&self) -> bool {
        self.typing.is_some()
    }

    /// A wheel or ring is up, and the knob is its.
    pub fn wheel_open(&self) -> bool {
        self.wheel.is_some()
    }

    /// What one wheel item shows and does for the app in front; none when it
    /// isn't for this app. A View slot whose ring holds a single view for this
    /// app (Full screen on a desktop player) is that view, one press away.
    fn choice_of(&self, item: &Item, layout: &Layout, app: Option<&App>) -> Option<Choice> {
        // Something that's only there now and then (Skip ad) shows only then.
        if item.only && !item.view.as_ref().is_some_and(|v| self.view_on(v)) {
            return None;
        }
        let r = self.resolve_item(item, layout, app);
        let kind = match r.as_ref().map(|r| r.target.clone()) {
            Some(Target::Action(Action::None)) | None => ItemKind::Unavailable,
            Some(Target::Action(a)) => ItemKind::Run(a),
            Some(Target::Turn(l, r2)) if l == Action::None && r2 == Action::None => ItemKind::Unavailable,
            Some(Target::Turn(l, r2)) => ItemKind::Adjust(l, r2, r.as_ref().map_or(220, |r| r.feel)),
            Some(Target::Wheel(w)) => ItemKind::Sub(w),
            Some(Target::List(l)) => ItemKind::List(l),
            Some(Target::Switch(then)) => ItemKind::Switch(then),
            Some(Target::Type(first)) => ItemKind::Type(first),
            Some(Target::Intent(_)) => ItemKind::Unavailable,
        };
        let label = r.as_ref().map_or_else(|| item.name(), |r| r.label.clone());
        // Why it can't be done here, when it can't: it stays put and says so.
        let why = (kind == ItemKind::Unavailable).then(|| self.why_of(item, layout, app)).flatten();
        // An app slot nobody filled (Work's action1–3) is left out, and
        // so is what this app can't do (Captions on a player without
        // them): a wheel shows only what works. A `none` you put on a
        // wheel yourself stays, greyed, where you put it, and so does one
        // that says why it can't be done here.
        if label.is_empty() || (kind == ItemKind::Unavailable && why.is_none() && matches!(item.target, Target::Intent(_))) {
            return None;
        }
        let mut choice = Choice::new(label, r.as_ref().map(|r| r.icon.clone()).unwrap_or_default(), kind, r.is_some_and(|r| r.confirm));
        choice.detail = why.unwrap_or_default();
        // A view that's on is marked; the View slot says which.
        choice.active = !item.only && item.view.as_ref().is_some_and(|v| self.view_on(v));
        // A view that closes with another key than opens it: the item's own,
        // else the one its intent gives for this app.
        let off = item.off.clone().or_else(|| match &item.target {
            Target::Intent(name) => app.and_then(|a| a.intents.get(name)).or_else(|| layout.intents.get(name)).and_then(|i| i.off.clone()),
            _ => None,
        });
        if let (true, Some(off)) = (choice.active, off) {
            choice.kind = ItemKind::Run(*off);
        }
        if let Target::Wheel(w) = &item.target {
            choice.detail = self.view_in(w, layout, app).unwrap_or_default();
            let ring = self.config.wheels.get(w).map(|w| w.items.as_slice()).unwrap_or_default();
            if ring.iter().any(|i| i.view.is_some()) {
                let inner: Vec<Choice> = ring.iter().filter(|i| !matches!(i.target, Target::Wheel(_))).filter_map(|i| self.choice_of(i, layout, app)).collect();
                match inner.len() {
                    0 => return None,
                    1 => return inner.into_iter().next(),
                    _ => {}
                }
            }
        }
        Some(choice)
    }

    /// A Chromium browser's own way of doing an intent, while one is in front:
    /// that browser's own key (Edge's F9), else Chromium's (Chrome's).
    fn chromium_intent(&self, name: &str) -> Option<&Item> {
        let chromium = &self.config.chromium;
        let here = |exe: &crate::config::Names| exe.0.iter().any(|e| e.eq_ignore_ascii_case(&self.focus.exe));
        let own = chromium.browser.values().filter(|b| here(&b.exe)).find_map(|b| b.intents.get(name));
        own.or_else(|| here(&chromium.exe).then(|| chromium.intents.get(name)).flatten())
    }

    /// Why an item can't be done here: its own word, else its intent's (the
    /// Chromium browser's, the app's, then the context's).
    fn why_of(&self, item: &Item, layout: &Layout, app: Option<&App>) -> Option<String> {
        if item.why.is_some() {
            return item.why.clone();
        }
        let Target::Intent(name) = &item.target else { return None };
        self.chromium_intent(name)
            .or_else(|| app.and_then(|a| a.intents.get(name)))
            .or_else(|| layout.intents.get(name))
            .and_then(|i| i.why.clone())
    }

    /// A view (theater, fullscreen…) is on in the window in front.
    fn view_on(&self, view: &str) -> bool {
        self.focus.views.iter().any(|v| v.eq_ignore_ascii_case(view))
    }

    /// The name of the view that's on among a wheel's items, for the item
    /// that opens it (View · Theater).
    fn view_in(&self, wheel: &str, layout: &Layout, app: Option<&App>) -> Option<String> {
        let items = &self.config.wheels.get(wheel)?.items;
        let on = items.iter().find(|i| i.view.as_ref().is_some_and(|v| self.view_on(v)))?;
        Some(self.resolve_item(on, layout, app).map_or_else(|| on.name(), |r| r.label))
    }

    /// The views the app in front shows in windows of their own, by title.
    pub fn app_views(&self) -> Option<&HashMap<String, crate::config::ViewWindow>> {
        self.app().map(|a| &a.views).filter(|v| !v.is_empty())
    }

    /// The App wheel says whose it is and what kind: "YouTube · Video",
    /// "Zen Browser · Browser", "Snipping Tool · Work", so you can see which
    /// wheel came up.
    pub fn app_wheel_title(&self) -> String {
        let kind = self.context_name().to_string();
        let who = self.app().map_or(self.focus.program.as_str(), |a| a.name.as_str()).trim();
        if who.is_empty() || who.eq_ignore_ascii_case(&kind) { kind } else { format!("{who} · {kind}") }
    }

    /// What the knob adjusts now, if anything: its label and icon.
    pub fn adjusting(&self) -> Option<(&str, &str)> {
        self.adjust.as_ref().map(|a| (a.label.as_str(), a.icon.as_str()))
    }

    /// Something is up that takes the knob: a wheel, typing, an adjuster, a
    /// confirm or the Alt+Tab switcher.
    pub fn holds_dial(&self) -> bool {
        self.wheel.is_some() || self.typing.is_some() || self.adjust.is_some() || self.confirm.is_some() || self.switching.is_some()
    }

    /// The dial has the Alt+Tab switcher open.
    pub fn switching(&self) -> bool {
        self.switching.is_some()
    }

    /// Everything on screen came down: what was open goes too, so that nothing
    /// out of sight takes the next press. A confirm can't go off, and the Alt+Tab
    /// switcher closes where you were.
    pub fn quiet(&mut self) -> Vec<Effect> {
        let mut out = Vec::new();
        if self.switching.take().is_some() {
            out.push(Effect::Run(Action::Switch(SwitchOp::Cancel)));
        }
        let typing = self.typing.is_some();
        self.end_typing();
        if self.wheel.take().is_some() || typing {
            out.push(Effect::WheelClosed);
        }
        self.close_adjust_and_confirm(&mut out);
        out
    }

    /// The field typed into takes a password: nothing typed there is learned.
    pub fn set_typing_private(&mut self, on: bool) -> Vec<Effect> {
        let mut out = Vec::new();
        if let Some(t) = self.typing.as_mut() {
            t.set_private(on);
            self.typing_done(&mut out);
        }
        out
    }

    // ---- input ----

    fn key_down(&mut self, key: KeyId, now: u64, out: &mut Vec<Effect>) {
        if let Some(t) = self.typing.as_mut() {
            t.key_down(Self::typing_press(key), now);
            self.typing_done(out);
            return;
        }
        if !self.ready_for_key(key, out) {
            return;
        }
        let Some(item) = self.layout().and_then(|layout| layout.key(key)).cloned() else { return };
        self.press_item(&item, key, now, out);
    }

    /// Clears what a key press ends. False when that's all it does.
    fn ready_for_key(&mut self, key: KeyId, out: &mut Vec<Effect>) -> bool {
        // A key while the switcher is open closes it where you were.
        if self.switching.take().is_some() {
            out.push(Effect::Run(Action::Switch(SwitchOp::Cancel)));
            return false;
        }
        // A key while a wheel is open: its own key closes it, the other wheel
        // key switches, anything else closes it and then acts.
        if let Some(w) = &self.wheel {
            let same = w.opened_by == Some(key);
            self.wheel = None;
            out.push(Effect::WheelClosed);
            if same {
                return false;
            }
        }
        self.close_adjust_and_confirm(out);
        true
    }

    /// Does what `item` says, for `key` going down.
    fn press_item(&mut self, item: &Item, key: KeyId, now: u64, out: &mut Vec<Effect>) {
        let Some(layout) = self.layout() else { return };
        let Some(resolved) = self.resolve_item(item, layout, self.app()) else {
            out.push(Effect::Unavailable { label: item.name() });
            return;
        };
        match resolved.target.clone() {
            Target::Wheel(name) => self.open_wheel(&name, Some(key), now, out),
            Target::Action(action) => self.run_named(action, &resolved, now, out),
            Target::Turn(left, right) => self.start_adjust(&resolved, left, right, false, now, out),
            Target::List(name) => out.push(Effect::ListWanted { name, title: resolved.label }),
            Target::Switch(then) => self.start_switch(then, now, out),
            Target::Type(first) => self.start_typing(first, now, out),
            Target::Intent(_) => {}
        }
    }

    /// Opens the Alt+Tab switcher on the window you were in before; `then`
    /// is a wheel that opens for the window you pick.
    fn start_switch(&mut self, then: Option<String>, now: u64, out: &mut Vec<Effect>) {
        self.switching = Some((now + self.config.settings.wheel_idle_ms, then));
        out.push(Effect::Run(Action::Switch(SwitchOp::Open)));
    }

    /// Takes the window in front of the switcher, then opens what comes next.
    fn pick_switch(&mut self, now: u64, out: &mut Vec<Effect>) {
        let Some((_, then)) = self.switching.take() else { return };
        out.push(Effect::Run(Action::Switch(SwitchOp::Pick)));
        match then.as_deref().map(|t| t.strip_prefix("list:").ok_or(t)) {
            // `switch:list:layouts`: pick a window, then lay it out.
            Some(Ok(list)) => out.push(Effect::ListWanted { name: list.to_string(), title: "Layout".into() }),
            Some(Err(wheel)) => self.open_wheel(wheel, None, now, out),
            None => {}
        }
    }

    fn key_up(&mut self, key: KeyId, now: u64, out: &mut Vec<Effect>) {
        if let Some(t) = self.typing.as_mut() {
            t.key_up(Self::typing_press(key), now);
            self.typing_done(out);
            return;
        }
        let hold_ms = self.config.settings.hold_ms;
        let Some(w) = self.wheel.as_mut() else { return };
        if w.held != Some(key) {
            return;
        }
        w.held = None;
        if w.moved {
            self.activate(now, out);
        } else if now.saturating_sub(w.opened_at) < hold_ms {
            // Tapped open: stays until a knob click, the key again, or idle.
            w.sticky = true;
            w.deadline = now + self.config.settings.wheel_idle_ms;
            let view = self.view(now);
            out.extend(view.map(Effect::Wheel));
        } else {
            self.wheel = None;
            out.push(Effect::WheelClosed);
        }
    }

    fn notch(&mut self, right: bool, pressed: bool, now: u64, out: &mut Vec<Effect>) {
        if let Some((at, _)) = self.switching.as_mut() {
            *at = now + self.config.settings.wheel_idle_ms;
            out.push(Effect::Run(Action::Switch(if right { SwitchOp::Next } else { SwitchOp::Previous })));
            return;
        }
        if let Some(t) = self.typing.as_mut() {
            // One step a notch: the bar is short, and a step too far is a wrong word.
            t.turn(right, pressed, now);
            self.typing_done(out);
            return;
        }
        if self.wheel.is_some() {
            // A long rotating ring moves further when turned fast; a wheel's
            // items keep one notch each, so they stay where your hand knows them.
            let rotating = self.wheel.as_ref().is_some_and(|w| w.rotating && w.items.len() > 12);
            let times = if rotating { self.acceleration(right, now).round() as usize } else { 1 };
            let Some(w) = self.wheel.as_mut() else { return };
            let n = w.items.len();
            if n == 0 {
                return;
            }
            // Cancel (no index) is a stop of its own, between the last item and the first.
            for _ in 0..times {
                let mut at = w.index.unwrap_or(n);
                // An empty place is passed over.
                loop {
                    at = if right { (at + 1) % (n + 1) } else { (at + n) % (n + 1) };
                    if at == n || w.items[at].kind != ItemKind::Empty {
                        break;
                    }
                }
                w.index = (at < n).then_some(at);
                // A fast turn stops at Cancel rather than flying past it.
                if w.index.is_none() {
                    break;
                }
            }
            self.wheel_moved(now, out);
            return;
        }
        if self.confirm.take().is_some() {
            out.push(Effect::ConfirmClosed);
            return;
        }
        let gain = self.acceleration(right, now);
        // A live stream has no speed: say so rather than send keys to nothing.
        if self.focus.live && self.adjust.as_ref().is_some_and(|a| a.icon == "speed") {
            out.push(Effect::NotNow { label: "Speed".into(), reason: "Live stream".into() });
            return;
        }
        if let Some(a) = self.adjust.as_mut() {
            a.deadline = a.idle.map(|idle| now + idle);
            let action = match (&a.pressed, pressed) {
                (Some((l, r)), true) => if right { r.clone() } else { l.clone() },
                _ => if right { a.right.clone() } else { a.left.clone() },
            };
            out.push(Effect::Turned { label: a.label.clone(), icon: a.icon.clone(), kind: TurnKind::Adjust, right });
            // An amount (brightness, the pointer) goes further on a spin; a
            // step (the next tab, zoom) is one a notch, so you can count them.
            let gain = if action.is_amount() { gain } else { 1.0 };
            out.extend(action.scaled(gain).into_iter().map(Effect::Run));
            return;
        }
        let knob = if pressed { Knob::PressTurn } else { Knob::Turn };
        let Some(r) = self.resolve_knob(knob).or_else(|| self.resolve_knob(Knob::Turn)) else { return };
        let (left, right_action) = match &r.target {
            Target::Turn(l, r) => (l.clone(), r.clone()),
            Target::Action(a) => a.as_turn(),
            _ => return,
        };
        let action = if right { right_action } else { left };
        if action == Action::None {
            out.push(Effect::Unavailable { label: r.label.clone() });
            return;
        }
        let kind = match &action {
            Action::Volume { .. } => TurnKind::Volume,
            Action::Seek(_) => TurnKind::Scrub,
            Action::Scroll { .. } => TurnKind::Scroll,
            _ if knob == Knob::PressTurn && matches!(self.context, Context::Video | Context::Music) => TurnKind::Scrub,
            _ => TurnKind::Other,
        };
        out.push(Effect::Turned { label: r.label.clone(), icon: r.icon.clone(), kind, right });
        out.extend(action.scaled(gain).into_iter().map(Effect::Run));
    }

    fn click(&mut self, now: u64, out: &mut Vec<Effect>) {
        if self.switching.is_some() {
            self.pick_switch(now, out);
            return;
        }
        if let Some(t) = self.typing.as_mut() {
            t.click(now);
            self.typing_done(out);
            if self.typing.is_none() {
                self.typing_closed_at = Some(now);
            }
            return;
        }
        // The second click of a double click that closed typing plays nothing.
        if self.typing_closed_at.take().is_some_and(|at| now.saturating_sub(at) < typing::DOUBLE_CLICK_MS) {
            return;
        }
        if self.wheel.is_some() {
            self.activate(now, out);
            return;
        }
        if let Some(c) = self.confirm.take() {
            out.push(Effect::ConfirmClosed);
            out.push(Effect::Did { label: c.label, icon: c.icon });
            out.push(Effect::Run(c.action));
            return;
        }
        // The pointer clicks and keeps moving; anything else is done.
        if let Some(a) = self.adjust.as_mut() {
            if let Some(click) = a.click.clone() {
                a.deadline = a.idle.map(|idle| now + idle);
                out.push(Effect::Run(click));
                return;
            }
            self.adjust = None;
            out.push(Effect::AdjustClosed);
            return;
        }
        let Some(r) = self.resolve_knob(Knob::Click) else { return };
        match r.target.clone() {
            Target::Action(a) => self.run_named(a, &r, now, out),
            Target::Wheel(name) => self.open_wheel(&name, None, now, out),
            Target::List(name) => out.push(Effect::ListWanted { name, title: r.label }),
            Target::Switch(then) => self.start_switch(then, now, out),
            Target::Type(first) => self.start_typing(first, now, out),
            _ => {}
        }
    }

    /// How much further this notch moves (1 to 3 times a step). Turning at an
    /// ordinary pace keeps every notch the same; only a spin speeds up, and
    /// it does so smoothly. The pace is averaged over the last few notches,
    /// because Bluetooth delivers some notches in pairs a few ms apart, and the
    /// gain climbs by at most half a step a notch, so no notch jumps.
    fn acceleration(&mut self, right: bool, now: u64) -> f32 {
        let spin = match self.spin.take() {
            Some(s) if s.right == right && now.saturating_sub(s.at) < SPIN_BREAK_MS && self.config.settings.acceleration => {
                let gap = now.saturating_sub(s.at) as f32;
                let pace = s.pace.map_or(gap, |p| p + 0.35 * (gap - p));
                let speed = ((SPIN_SLOW_MS - pace) / (SPIN_SLOW_MS - SPIN_FAST_MS)).clamp(0.0, 1.0);
                let want = 1.0 + speed * (SPIN_MAX_GAIN - 1.0);
                Spin { right, at: now, pace: Some(pace), gain: want.min(s.gain + 0.5) }
            }
            _ => Spin { right, at: now, pace: None, gain: 1.0 },
        };
        let gain = spin.gain;
        self.spin = Some(spin);
        gain
    }

    fn run_named(&mut self, action: Action, r: &Resolved, now: u64, out: &mut Vec<Effect>) {
        if action == Action::None {
            out.push(Effect::Unavailable { label: r.label.clone() });
            return;
        }
        if r.confirm {
            self.confirm = Some(Pending { label: r.label.clone(), icon: r.icon.clone(), action, deadline: now + CONFIRM_MS });
            out.push(Effect::Confirm { label: r.label.clone(), icon: r.icon.clone(), ms: CONFIRM_MS });
            return;
        }
        if action == Action::HandBack {
            out.push(Effect::HandBack);
            return;
        }
        out.push(Effect::Did { label: r.label.clone(), icon: r.icon.clone() });
        if action == Action::Window(WindowOp::All) {
            // All the windows are up: the knob goes through them and picks.
            self.switching = Some((now + self.config.settings.wheel_idle_ms, None));
        }
        out.push(Effect::Run(action));
    }

    fn start_adjust(&mut self, r: &Resolved, left: Action, right: Action, global: bool, now: u64, out: &mut Vec<Effect>) {
        if left == Action::None && right == Action::None {
            out.push(Effect::Unavailable { label: r.label.clone() });
            return;
        }
        // The pointer: turning moves it across, pressing and turning moves it
        // up and down, a click clicks.
        let (pressed, click) = match (&left, &right) {
            (Action::Pointer { dx: l, .. }, Action::Pointer { dx: r, .. }) => {
                (Some((Action::Pointer { dx: 0, dy: *l }, Action::Pointer { dx: 0, dy: *r })), Some(Action::Click { right: false }))
            }
            _ => (None, None),
        };
        // It holds the knob until you end it, unless a time is set. The focus
        // timer starts by itself once you stop turning.
        let idle = match (&left, self.config.settings.adjust_idle_ms) {
            (Action::Timer(_), 0) => Some(TIMER_START_MS),
            (_, 0) => None,
            (_, ms) => Some(ms),
        };
        let action = right.clone();
        self.adjust = Some(Adjust {
            label: r.label.clone(),
            icon: r.icon.clone(),
            left,
            right,
            pressed,
            click,
            feel: r.feel,
            idle,
            deadline: idle.map(|idle| now + idle),
            global,
            window: self.focus.window,
        });
        out.push(Effect::Adjusting { label: r.label.clone(), icon: r.icon.clone(), action });
    }

    // ---- wheels ----

    fn open_wheel(&mut self, name: &str, key: Option<KeyId>, now: u64, out: &mut Vec<Effect>) {
        let Some(layout) = self.layout() else { return };
        let app = self.app();
        let (title, items): (String, Vec<Item>) = if name == "app" {
            (self.app_wheel_title(), app.and_then(|a| a.wheel.clone()).unwrap_or_else(|| layout.wheel.clone()))
        } else if name == KEYS_WHEEL {
            // What the dial's keys do here, for a hand without them. The two
            // that open wheels are how you got here.
            let keys = KeyId::ALL.iter().filter(|k| !matches!(k, KeyId::SideLeftLower | KeyId::SideRightLower));
            let items = keys.filter_map(|k| layout.key(*k)).chain(layout.knob(Knob::Click)).cloned().collect();
            ("Keys".to_string(), items)
        } else {
            match self.config.wheels.get(name) {
                Some(w) => (w.title.clone(), w.items.clone()),
                None => return,
            }
        };
        let choices: Vec<Choice> = items.iter().filter_map(|item| self.choice_of(item, layout, app)).collect();
        if choices.is_empty() {
            return;
        }
        let mut choices: Vec<Choice> = choices;
        // A web page that plays (YouTube, a film site) still needs the browser:
        // Page back, Page forward, Refresh, Tabs and Spaces join its App wheel,
        // and Tabs is its dial job, one notch left of Cancel, as in the browser.
        // Only for a page: not a browser window of another kind (a pop-out).
        let page = app.is_none_or(|a| a.matcher.browser);
        let page_controls = name == "app" && page && self.context != Context::Browser && self.is_browser(&self.focus.exe);
        if let Some(browser) = page_controls.then(|| self.config.layout(Context::Browser)).flatten() {
            let mut tabs = choices.iter().position(|c| c.label == "Tabs").map(|at| choices.remove(at));
            // The site's own first six keep the ring; the browser's come
            // next (Page back on the ring, the rest behind More).
            let mut at = choices.len().min(6);
            for intent in ["back", "forward", "reload", "spaces", "tabs"] {
                let Some(item) = browser.intents.get(intent) else { continue };
                let Some(label) = &item.label else { continue };
                let kind = match &item.target {
                    Target::Action(a) => ItemKind::Run(a.clone()),
                    Target::Turn(l, r) => ItemKind::Adjust(l.clone(), r.clone(), item.turn_feel()),
                    _ => continue,
                };
                if !choices.iter().any(|c| &c.label == label) {
                    let choice = Choice::new(label.clone(), item.icon.clone().unwrap_or_default(), kind, false);
                    if intent == "tabs" {
                        tabs = Some(choice);
                    } else {
                        choices.insert(at, choice);
                        at += 1;
                    }

                }
            }
            choices.extend(tabs);
        }
        // What doesn't fit on the ring waits behind More, in a rotating ring,
        // at the bottom, the farthest turn: the four either side of Cancel are
        // the wheel's first eight, in its order. On an App wheel the last item
        // listed is the app's dial job, and it keeps its place one notch left.
        if choices.len() > RING_MAX {
            let job = if name == "app" { choices.pop() } else { None };
            let rest = choices.split_off(RING_ITEMS - usize::from(job.is_some()));
            choices.extend(job);
            choices.insert(RING_ITEMS / 2, Choice::new("More".into(), "more".into(), ItemKind::More(rest), false));
        }

        self.wheel = Some(OpenWheel {
            name: name.to_string(),
            title,
            hand: self.hand,
            items: choices,
            rotating: false,
            global: name != "app" && name != KEYS_WHEEL,
            index: None,
            held: key,
            opened_by: key,
            opened_at: now,
            moved: false,
            sticky: key.is_none(),
            deadline: now + self.config.settings.wheel_idle_ms,
            live: None,
            places: false,
            careful: None,
            lit_at: now,
        });
        out.extend(self.view(now).map(Effect::Wheel));
    }

    /// A rotating ring: opened from a wheel or a list, so it stays until a
    /// click, a key, or a longer idle time (there may be a lot to look at).
    fn open_ring(&mut self, title: String, items: Vec<Choice>, global: bool, now: u64, out: &mut Vec<Effect>) {
        if items.is_empty() {
            return;
        }
        self.wheel = Some(OpenWheel {
            name: String::new(),
            title,
            hand: self.hand,
            items,
            rotating: true,
            global,
            index: None,
            held: None,
            opened_by: None,
            opened_at: now,
            moved: false,
            sticky: true,
            deadline: now + self.config.settings.wheel_idle_ms * 2,
            live: None,
            places: false,
            careful: None,
            lit_at: now,
        });
        out.extend(self.view(now).map(Effect::Wheel));
    }

    fn activate(&mut self, now: u64, out: &mut Vec<Effect>) {
        let Some(w) = self.wheel.take() else { return };
        let Some(choice) = w.index.map(|i| w.items[i].clone()) else {
            out.push(Effect::WheelClosed);
            return;
        };
        match choice.kind {
            ItemKind::Sub(name) => {
                out.push(Effect::WheelClosed);
                self.open_wheel(&name, None, now, out);
            }
            ItemKind::List(name) => {
                out.push(Effect::WheelClosed);
                out.push(Effect::ListWanted { name, title: choice.label });
            }
            ItemKind::Switch(then) => {
                out.push(Effect::WheelClosed);
                self.start_switch(then, now, out);
            }
            ItemKind::Type(first) => {
                out.push(Effect::WheelClosed);
                self.start_typing(first, now, out);
            }
            // A live ring already applied it: a click keeps it.
            ItemKind::Run(_) if w.live.is_some() => {
                out.push(Effect::WheelClosed);
                out.push(Effect::Did { label: choice.label, icon: "check".into() });
            }
            ItemKind::More(rest) => {
                out.push(Effect::WheelClosed);
                self.open_ring(w.title, rest, w.global, now, out);
            }
            // What can't be done here says why, when it knows.
            ItemKind::Unavailable if !choice.detail.is_empty() => {
                out.push(Effect::WheelClosed);
                out.push(Effect::NotNow { label: choice.label, reason: choice.detail });
            }
            ItemKind::Unavailable => {
                out.push(Effect::WheelClosed);
                out.push(Effect::Unavailable { label: choice.label });
            }
            ItemKind::Place(i) => {
                out.push(Effect::WheelClosed);
                out.push(Effect::Placed(i));
            }
            ItemKind::Empty => out.push(Effect::WheelClosed),
            ItemKind::Run(action) => {
                out.push(Effect::WheelClosed);
                let r = Resolved { target: Target::Action(action.clone()), label: choice.label, icon: choice.icon, feel: 255, confirm: choice.confirm };
                self.run_named(action, &r, now, out);
            }
            ItemKind::Adjust(left, right, feel) => {
                out.push(Effect::WheelClosed);
                let r = Resolved { target: Target::Turn(left.clone(), right.clone()), label: choice.label, icon: choice.icon, feel, confirm: false };
                self.start_adjust(&r, left, right, w.global, now, out);
            }
        }
        out.push(Effect::WheelChose);
    }

    fn view(&self, now: u64) -> Option<WheelView> {
        self.wheel.as_ref().map(|w| WheelView {
            title: w.title.clone(),
            items: w
                .items
                .iter()
                .map(|c| WheelItem {
                    label: c.label.clone(),
                    icon: c.icon.clone(),
                    enabled: c.kind != ItemKind::Unavailable,
                    detail: c.detail.clone(),
                    art: c.art.clone(),
                    active: c.active,
                    empty: c.kind == ItemKind::Empty,
                })
                .collect(),
            index: w.index,
            sticky: w.sticky,
            rotating: w.rotating,
            closes_in: w.held.is_none().then(|| w.deadline.saturating_sub(now)),
            pointer: w.hand != Hand::Dial,
            ..Default::default()
        })
    }

    fn close_adjust_and_confirm(&mut self, out: &mut Vec<Effect>) {
        if self.adjust.take().is_some() {
            out.push(Effect::AdjustClosed);
        }
        if self.confirm.take().is_some() {
            out.push(Effect::ConfirmClosed);
        }
    }


    // ---- resolution ----

    fn layout(&self) -> Option<&Layout> {
        self.config.layout(self.context)
    }

    fn app(&self) -> Option<&App> {
        self.app.map(|i| &self.config.apps[i])
    }

    fn resolve_knob(&self, knob: Knob) -> Option<Resolved> {
        let layout = self.layout()?;
        layout.knob(knob).and_then(|i| self.resolve_item(i, layout, self.app()))
    }

    /// An item through the app in front and the context: intents become the
    /// app's way of doing them (or the context's), with the context's words.
    fn resolve_item(&self, item: &Item, layout: &Layout, app: Option<&App>) -> Option<Resolved> {
        let (target, label, icon, feel, confirm) = match &item.target {
            Target::Intent(name) if !name.is_empty() => {
                let base = layout.intents.get(name);
                // What a Chromium browser does its own way beats the app's keys:
                // they're the browser's, not the page's (no pop-out key).
                let over = self.chromium_intent(name).or_else(|| app.and_then(|a| a.intents.get(name)));
                let target = match over.map(|o| &o.target) {
                    Some(Target::Intent(n)) if n.is_empty() => base?.target.clone(),
                    Some(t) => t.clone(),
                    None => base?.target.clone(),
                };
                let pick = |f: fn(&Item) -> Option<String>| item_field(item, f).or_else(|| over.and_then(f)).or_else(|| base.and_then(f));
                let label = pick(|i| i.label.clone()).unwrap_or_else(|| name.replace('_', " "));
                let icon = pick(|i| i.icon.clone()).unwrap_or_default();
                let feel = item.feel.or_else(|| over.and_then(|o| o.feel)).or_else(|| base.and_then(|b| b.feel));
                let confirm = item.confirm || over.is_some_and(|o| o.confirm) || base.is_some_and(|b| b.confirm);
                (target, label, icon, feel, confirm)
            }
            other => (other.clone(), item.name(), item.icon.clone().unwrap_or_default(), item.feel, item.confirm),
        };
        let feel = feel.unwrap_or_else(|| match &target {
            Target::Turn(_, r) => crate::label::default_feel(r),
            Target::Action(a) => crate::label::default_feel(a),
            _ => 255,
        });
        Some(Resolved { target, label, icon, feel, confirm })
    }

    /// Context and app entry for a window: a matching app decides, then a
    /// full-screen game, then a browser's page, then anything that plays.
    fn select(&self, focus: &Focus) -> (Context, Option<usize>) {
        let is_browser = self.config.settings.browsers.iter().any(|b| b.eq_ignore_ascii_case(&focus.exe));
        let title = focus.title.to_lowercase();
        let mut best: Option<(usize, u8)> = None;
        for (i, app) in self.config.apps.iter().enumerate() {
            let m = &app.matcher;
            if m.browser && !is_browser {
                continue;
            }
            if app.when == When::Playing && focus.playing.is_none() {
                continue;
            }
            let mut score = 0;
            if let Some(exe) = &m.exe {
                if !exe.0.iter().any(|e| e.eq_ignore_ascii_case(&focus.exe)) {
                    continue;
                }
                score += 1;
            }
            if let Some(u) = &m.url {
                if focus.url.is_empty() || !focus.url.to_lowercase().contains(&u.to_lowercase()) {
                    continue;
                }
                score += 4;
            }
            if let Some(class) = &m.class {
                if !class.0.iter().any(|c| c.eq_ignore_ascii_case(&focus.class)) {
                    continue;
                }
                score += 2;
            }
            // A pop-out is its own window, whatever page it came from: a
            // page's pop-out has its page's title (YouTube's), and wins.
            if let Some(kind) = &m.pop_out {
                if !kind.eq_ignore_ascii_case(&focus.pop_out) {
                    continue;
                }
                score += 8;
            }
            if let Some(t) = &m.title {
                // The longest matching text wins (YouTube Music over YouTube).
                let Some(len) = t.0.iter().filter(|t| title.contains(&t.to_lowercase())).map(|t| t.len()).max() else { continue };
                score += 2 + (len.min(40) as u8) / 8;
            }
            if score > 0 && best.is_none_or(|(_, s)| score > s) {
                best = Some((i, score));
            }
        }
        if let Some((i, _)) = best {
            if let Some(context) = self.config.apps[i].context {
                return (context, Some(i));
            }
        }
        let app = best.map(|(i, _)| i);
        let context = if focus.game {
            Context::Game
        } else if is_browser {
            focus.playing.unwrap_or(Context::Browser)
        } else if let Some(kind) = focus.playing {
            kind
        } else {
            Context::Work
        };
        (context, app)
    }
}

fn item_field(item: &Item, f: fn(&Item) -> Option<String>) -> Option<String> {
    f(item)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::AudioTarget;
    use Control as C;

    fn engine() -> Engine {
        Engine::new(Config::defaults())
    }

    fn keys(combo: &str) -> Action {
        Action::Keys(crate::keys::parse_combo(combo).unwrap())
    }

    fn runs(effects: &[Effect]) -> Vec<Action> {
        effects.iter().filter_map(|e| if let Effect::Run(a) = e { Some(a.clone()) } else { None }).collect()
    }

    fn at(exe: &str, title: &str, playing: Option<Context>) -> Focus {
        Focus { exe: exe.into(), title: title.into(), playing, ..Focus::default() }
    }

    #[test]
    fn the_trace_never_shows_what_was_typed() {
        let typed = Effect::Run(Action::Text("my secret".into())).traced();
        assert!(typed.contains("Run") && !typed.contains("secret"), "{typed}");
        let view = WheelView { typing: Some(Box::default()), ..Default::default() };
        assert_eq!(Effect::Wheel(view).traced(), "Wheel(typing)");
        let view = WheelView { items: vec![WheelItem { label: "Copy".into(), detail: "482910".into(), ..Default::default() }], ..Default::default() };
        let said = Effect::Wheel(view).traced();
        assert!(said.contains("Copy") && !said.contains("482910"), "{said}");
        assert_eq!(Effect::WheelClosed.traced(), "WheelClosed");
    }

    #[test]
    fn contexts_follow_what_is_in_front() {
        let mut e = engine();
        assert_eq!(e.context(), Context::Work);
        e.set_focus(&at("zen.exe", "Rust docs — Zen Browser", None));
        assert_eq!(e.context(), Context::Browser);
        // YouTube open but nothing playing stays a browser; playing, it is video.
        e.set_focus(&at("zen.exe", "Home - YouTube — Zen Browser", None));
        assert_eq!(e.context(), Context::Browser);
        let fx = e.set_focus(&at("zen.exe", "A talk - YouTube — Zen Browser", Some(Context::Video)));
        assert_eq!(e.context(), Context::Video);
        assert_eq!(e.profile_name(), "YouTube");
        assert!(matches!(fx.as_slice(), [Effect::ContextChanged { context: Context::Video, .. }]));
        e.set_focus(&at("chrome.exe", "Song - YouTube Music", Some(Context::Video)));
        assert_eq!((e.context(), e.profile_name()), (Context::Music, "YouTube Music"));
        e.set_focus(&at("PotPlayerMini64.exe", "movie.mkv", None));
        assert_eq!(e.context(), Context::Video);
        e.set_focus(&at("app.exe", "Venuta", None));
        assert_eq!(e.context(), Context::Music);
        e.set_focus(&at("unknownplayer.exe", "x", Some(Context::Music)));
        assert_eq!(e.context(), Context::Music);
        e.set_focus(&Focus { exe: "eldenring.exe".into(), game: true, ..Focus::default() });
        assert_eq!(e.context(), Context::Game);
        e.set_focus(&at("Code.exe", "main.rs", None));
        assert_eq!((e.context(), e.profile_name()), (Context::Work, "VS Code"));
    }

    #[test]
    fn the_same_key_means_the_same_thing_everywhere() {
        let mut e = engine();
        // Back: undo in work, page back in a browser, 10 s back in any video.
        assert_eq!(runs(&e.on_input(C::SideLeftUpper, true, 0)), vec![keys("ctrl+z")]);
        e.set_focus(&at("zen.exe", "docs", None));
        assert_eq!(runs(&e.on_input(C::SideLeftUpper, true, 10)), vec![keys("browser_back")]);
        e.set_focus(&at("zen.exe", "x - YouTube", Some(Context::Video)));
        let fx = e.on_input(C::SideLeftUpper, true, 20);
        assert_eq!(runs(&fx), vec![keys("j")]);
        assert_eq!(fx[0], Effect::Did { label: "Back 10 s".into(), icon: "rewind".into() });
        e.set_focus(&at("vlc.exe", "film", None));
        assert_eq!(runs(&e.on_input(C::SideLeftUpper, true, 30)), vec![keys("alt+left")]);
        e.set_focus(&at("PotPlayerMini64.exe", "film", None));
        let fx = e.on_input(C::SideLeftUpper, true, 40);
        assert_eq!(fx[0], Effect::Did { label: "Back 5 s".into(), icon: "rewind".into() });
        e.set_focus(&at("app.exe", "Venuta", None));
        assert_eq!(runs(&e.on_input(C::SideLeftUpper, true, 50)), vec![Action::Seek(-10)]);
        // Keys never act on release.
        assert_eq!(e.on_input(C::SideLeftUpper, false, 90), vec![]);
    }

    #[test]
    fn sound_is_the_same_in_every_context() {
        let mut e = engine();
        for focus in [at("Code.exe", "x", None), at("zen.exe", "x", None), at("app.exe", "Venuta", None)] {
            e.set_focus(&focus);
            let fx = e.on_input(C::KnobRight, true, 10_000);
            assert_eq!(runs(&fx), vec![Action::Volume { target: AudioTarget::Playing, delta: 2 }], "{focus:?}");
            assert!(matches!(fx[0], Effect::Turned { kind: TurnKind::Volume, .. }));
            assert_eq!(runs(&e.on_input(C::KnobPress, true, 20_000)), vec![Action::Keys(vec![0xB3])]);
        }
        e.set_focus(&Focus { exe: "game.exe".into(), game: true, ..Focus::default() });
        assert_eq!(runs(&e.on_input(C::KnobRight, true, 30_000)), vec![Action::Volume { target: AudioTarget::Master, delta: 2 }]);
        assert_eq!(runs(&e.on_input(C::KnobPressRight, true, 40_000)), vec![Action::Volume { target: AudioTarget::Background, delta: 2 }]);
    }

    #[test]
    fn press_turn_scrubs_media_and_scrolls_pages() {
        let mut e = engine();
        let fx = e.on_input(C::KnobPressRight, true, 0);
        assert!(matches!(fx[0], Effect::Turned { kind: TurnKind::Scroll, .. }));
        e.set_focus(&at("zen.exe", "x - YouTube", Some(Context::Video)));
        let fx = e.on_input(C::KnobPressLeft, true, 1000);
        assert_eq!(runs(&fx), vec![keys("left")]);
        assert!(matches!(fx[0], Effect::Turned { kind: TurnKind::Scrub, .. }));
    }

    #[test]
    fn a_held_wheel_runs_what_is_highlighted_on_release() {
        let mut e = engine();
        let fx = e.on_input(C::SideLeftLower, true, 0);
        let Effect::Wheel(view) = &fx[0] else { panic!("{fx:?}") };
        assert_eq!((view.title.as_str(), view.items.len(), view.index), ("System", 9, None));
        assert_eq!(e.take_feel_change(), Some(255));
        for t in [100, 300, 500, 700, 900, 1000] {
            e.on_input(C::KnobRight, true, t);
        }
        let fx = e.on_input(C::KnobRight, true, 1100);
        assert!(matches!(&fx[0], Effect::Wheel(v) if v.index == Some(6)));
        let fx = e.on_input(C::KnobLeft, true, 1300);
        assert!(matches!(&fx[0], Effect::Wheel(v) if v.index == Some(5)));
        let fx = e.on_input(C::KnobRight, true, 1400);
        assert!(matches!(&fx[0], Effect::Wheel(v) if v.index == Some(6)));
        let fx = e.on_input(C::SideLeftLower, false, 1500);
        assert_eq!(fx[0], Effect::WheelClosed);
        assert!(fx.contains(&Effect::ListWanted { name: "sound".into(), title: "Sound".into() }), "{fx:?}");
        assert_eq!(e.take_feel_change(), Some(110));
    }

    #[test]
    fn a_tapped_wheel_stays_open_and_a_click_runs() {
        let mut e = engine();
        e.on_input(C::SideLeftLower, true, 0);
        let fx = e.on_input(C::SideLeftLower, false, 120);
        assert!(matches!(&fx[0], Effect::Wheel(v) if v.sticky));
        e.on_input(C::KnobLeft, true, 500);
        let fx = e.on_input(C::KnobPress, true, 900);
        assert_eq!(fx[0], Effect::WheelClosed);
        // Left from nothing wraps to the last item: Tools, a second wheel.
        let Effect::Wheel(tools) = &fx[1] else { panic!("{fx:?}") };
        assert_eq!(tools.title, "Tools");
        assert!(tools.sticky);
        // Waiting closes it.
        assert_eq!(e.next_deadline(), Some(900 + 5000));
        assert_eq!(e.tick(5900), vec![Effect::WheelClosed]);
    }

    #[test]
    fn a_wheel_says_when_it_closes_by_itself_and_whether_it_chose() {
        let mut e = engine();
        // Held open it stays; tapped open it counts down from the idle time.
        let fx = e.on_input(C::SideLeftLower, true, 0);
        assert!(matches!(&fx[0], Effect::Wheel(v) if v.closes_in.is_none()));
        let fx = e.on_input(C::SideLeftLower, false, 120);
        assert!(matches!(&fx[0], Effect::Wheel(v) if v.closes_in == Some(5000)));
        // A click on Cancel only closes; a click on an item also says it chose.
        let fx = e.on_input(C::KnobPress, true, 400);
        assert!(fx.contains(&Effect::WheelClosed) && !fx.contains(&Effect::WheelChose));
        e.on_input(C::SideLeftLower, true, 1000);
        e.on_input(C::SideLeftLower, false, 1100);
        e.on_input(C::KnobRight, true, 1300);
        let fx = e.on_input(C::KnobPress, true, 1500);
        assert!(fx.contains(&Effect::WheelClosed) && fx.contains(&Effect::WheelChose));
    }

    #[test]
    fn turning_back_to_cancel_runs_nothing() {
        let mut e = engine();
        // Held: one notch onto Microphone, one back onto Cancel, release.
        e.on_input(C::SideLeftLower, true, 0);
        e.on_input(C::KnobRight, true, 100);
        let fx = e.on_input(C::KnobLeft, true, 300);
        assert!(matches!(&fx[0], Effect::Wheel(v) if v.index.is_none()));
        assert_eq!(e.on_input(C::SideLeftLower, false, 600), vec![Effect::WheelClosed]);
        // Tapped open: all the way round (9 items, then Cancel) and click.
        e.on_input(C::SideLeftLower, true, 1000);
        e.on_input(C::SideLeftLower, false, 1100);
        for i in 0..10 {

            e.on_input(C::KnobRight, true, 1200 + i * 200);
        }
        assert_eq!(e.on_input(C::KnobPress, true, 3500), vec![Effect::WheelClosed]);
    }

    #[test]
    fn long_wheels_keep_the_rest_behind_more() {
        let mut e = engine();
        e.set_focus(&at("zen.exe", "docs", None));
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
        let labels: Vec<&str> = view.items.iter().map(|i| i.label.as_str()).collect();
        // Four each side of Cancel, More at the bottom, Tabs one notch left.
        assert_eq!(labels, ["Close tab", "Reopen tab", "Refresh", "New tab", "More", "Full screen", "Zoom", "Spaces", "Tabs"]);
        // Five notches either way is More; choosing it opens the other eleven as a rotating ring.
        for t in [100, 150, 200, 250, 300] {
            e.on_input(C::KnobLeft, true, t);
        }
        let fx = e.on_input(C::SideRightLower, false, 400);
        assert_eq!(fx[0], Effect::WheelClosed);
        let Effect::Wheel(more) = &fx[1] else { panic!("{fx:?}") };
        assert!(more.rotating && more.sticky && more.index.is_none());
        assert_eq!(more.items.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), ["Pop out video", "Reader view", "Mute tab", "Downloads", "Bookmark", "History", "Split view", "Compact mode", "Copy page link", "Page screenshot", "Find"]);
        e.on_input(C::KnobRight, true, 600);
        e.on_input(C::KnobRight, true, 700);
        assert_eq!(runs(&e.on_input(C::KnobPress, true, 800)), vec![keys("f9")]);
    }

    #[test]
    fn tabs_is_one_notch_left_in_the_browser() {
        let mut e = engine();
        e.set_focus(&at("zen.exe", "docs", None));
        e.on_input(C::SideRightLower, true, 0);
        e.on_input(C::KnobLeft, true, 100);
        let fx = e.on_input(C::SideRightLower, false, 400);
        assert!(matches!(&fx[1], Effect::Adjusting { label, .. } if label == "Tabs"), "{fx:?}");
        assert_eq!(runs(&e.on_input(C::KnobRight, true, 600)), vec![keys("ctrl+pagedown")]);
    }

    /// System wheel → Windows → Pick window: the switcher, then the Windows
    /// layouts for the window picked; turning tries each one on at once.
    #[test]
    fn pick_and_lay_out_tries_layouts_as_you_turn() {
        use crate::action::WindowOp;
        let mut e = engine();
        e.on_input(C::SideLeftLower, true, 0);
        e.on_input(C::SideLeftLower, false, 80);
        for t in [100, 200, 300, 400] {
            e.on_input(C::KnobRight, true, t);
        }
        let fx = e.on_input(C::KnobPress, true, 600);
        let Effect::Wheel(windows) = &fx[1] else { panic!("{fx:?}") };
        assert_eq!(windows.title, "Windows");
        e.on_input(C::KnobRight, true, 700);
        e.on_input(C::KnobRight, true, 800);
        assert_eq!(runs(&e.on_input(C::KnobPress, true, 900)), vec![Action::Switch(SwitchOp::Open)]);
        e.on_input(C::KnobRight, true, 1000);
        let fx = e.on_input(C::KnobPress, true, 1200);
        assert_eq!(runs(&fx), vec![Action::Switch(SwitchOp::Pick)]);
        assert_eq!(fx[1], Effect::ListWanted { name: "layouts".into(), title: "Layout".into() });
        // The daemon offers the layouts; each one is tried on as it comes under the marker.
        let layout = |i: u8| ListEntry { label: format!("Layout {i}"), detail: String::new(), icon: String::new(), art: None, active: false, target: Target::Action(Action::Window(WindowOp::Layout(i))) };
        e.open_live_list("Layout", vec![layout(0), layout(1)], Some(Action::Window(WindowOp::Restore)), 1300);
        assert_eq!(runs(&e.on_input(C::KnobRight, true, 1400)), vec![Action::Window(WindowOp::Layout(0))]);
        assert_eq!(runs(&e.on_input(C::KnobRight, true, 1600)), vec![Action::Window(WindowOp::Layout(1))]);
        // Back to Cancel puts the window back; clicking there closes.
        e.on_input(C::KnobLeft, true, 1800);
        assert_eq!(runs(&e.on_input(C::KnobLeft, true, 2000)), vec![Action::Window(WindowOp::Restore)]);
        assert_eq!(e.on_input(C::KnobPress, true, 2200), vec![Effect::WheelClosed]);
        // A click on a layout keeps it, without doing it twice.
        e.open_live_list("Layout", vec![layout(0), layout(1)], Some(Action::Window(WindowOp::Restore)), 3000);
        e.on_input(C::KnobRight, true, 3100);
        let fx = e.on_input(C::KnobPress, true, 3300);
        assert!(runs(&fx).is_empty());
        assert!(matches!(&fx[1], Effect::Did { label, .. } if label == "Layout 0"));
    }

    #[test]
    fn typing_ends_when_the_window_changes_even_within_one_app() {
        let mut e = engine();
        let first = Focus { window: 1, ..at("Code.exe", "one", None) };
        e.set_focus(&first);
        e.start_typing(None, 0, &mut Vec::new());
        assert!(e.typing_open());
        // The same window under a new title carries on.
        assert!(e.set_focus(&Focus { title: "one, edited".into(), ..first.clone() }).is_empty());
        assert!(e.typing_open());
        let fx = e.set_focus(&Focus { window: 2, ..first });
        assert!(fx.contains(&Effect::WheelClosed));
        assert!(!e.typing_open());
    }

    /// Typing open in one window of Code.
    fn typing_in_a_window() -> (Engine, Focus) {
        let mut e = engine();
        let front = Focus { window: 1, ..at("Code.exe", "one", None) };
        e.set_focus(&front);
        e.start_typing(None, 0, &mut Vec::new());
        (e, front)
    }

    /// Spells "The", ready for Space: the commonest word for its keys in any
    /// list. Picks up at `start`.
    fn spell_the(e: &mut Engine, start: u64) {
        for (n, key) in [C::SideRightUpper, C::TopMiddle, C::TopLeft].into_iter().enumerate() {
            let t = start + n as u64 * 200;
            e.on_input(key, true, t);
            e.on_input(key, false, t + 80);
        }
    }

    /// The view typing opens with.
    fn fresh_typing(e: &mut Engine, now: u64) -> TypingView {
        let mut out = Vec::new();
        e.start_typing(None, now, &mut out);
        out.into_iter().find_map(|fx| if let Effect::Wheel(view) = fx { view.typing } else { None }).map(|view| *view).expect("typing's view")
    }

    #[test]
    fn typing_closes_once_when_the_window_and_the_app_both_change() {
        let (mut e, _) = typing_in_a_window();
        let fx = e.set_focus(&Focus { window: 2, ..at("zen.exe", "docs", None) });
        assert_eq!(fx.iter().filter(|f| **f == Effect::WheelClosed).count(), 1, "{fx:?}");
        assert!(!e.typing_open());
    }

    #[test]
    fn a_word_half_typed_stays_behind_when_the_window_changes() {
        let (mut e, front) = typing_in_a_window();
        spell_the(&mut e, 100);
        let fx = e.set_focus(&Focus { window: 2, ..front });
        assert!(runs(&fx).is_empty(), "{fx:?}");
        assert_eq!(fresh_typing(&mut e, 2000).word, "");
    }

    #[test]
    fn what_typing_learned_outlives_the_window_it_was_learned_in() {
        let (mut e, front) = typing_in_a_window();
        spell_the(&mut e, 100);
        e.on_input(C::SideLeftUpper, true, 800);
        e.on_input(C::SideLeftUpper, false, 900);
        // Nothing to save while typing is open.
        assert_eq!(e.take_typing_memory(), None);
        e.set_focus(&Focus { window: 2, ..front });
        assert!(e.take_typing_memory().is_some_and(|m| m.counts.get("the") == Some(&1)));
        assert_eq!(e.take_typing_memory(), None);
    }

    #[test]
    fn delete_cant_reach_back_into_the_window_before() {
        let (mut e, front) = typing_in_a_window();
        spell_the(&mut e, 100);
        e.on_input(C::SideLeftUpper, true, 800);
        assert_eq!(runs(&e.on_input(C::SideLeftUpper, false, 900)), vec![Action::Text("The ".into())]);
        e.set_focus(&Focus { window: 2, ..front });
        e.start_typing(None, 1000, &mut Vec::new());
        // One backspace of the app's own, not four to take the word back.
        assert_eq!(runs(&e.on_input(C::SideLeftLower, true, 1100)), vec![Action::Keys(vec![0x08])]);
    }

    #[test]
    fn a_key_let_go_after_the_window_changed_does_nothing() {
        let (mut e, front) = typing_in_a_window();
        e.on_input(C::TopRight, true, 100);
        e.set_focus(&Focus { window: 2, ..front });
        assert!(e.on_input(C::TopRight, false, 180).is_empty());
        assert_eq!(e.tick(5000), Vec::new());
    }

    #[test]
    fn a_password_field_doesnt_follow_into_the_next_window() {
        let (mut e, front) = typing_in_a_window();
        e.set_typing_private(true);
        spell_the(&mut e, 100);
        e.on_input(C::SideLeftUpper, true, 800);
        e.on_input(C::SideLeftUpper, false, 900);
        e.set_focus(&Focus { window: 2, ..front });
        assert_eq!(e.take_typing_memory(), None);
        assert!(!fresh_typing(&mut e, 2000).private);
    }

    #[test]
    fn typing_kept_through_a_reload_still_ends_with_its_window() {
        let (mut e, front) = typing_in_a_window();
        assert!(e.set_config(Config::defaults()).is_empty());
        assert!(e.typing_open());
        assert_eq!(e.set_focus(&Focus { window: 2, ..front }), vec![Effect::WheelClosed]);
    }

    #[test]
    fn coming_back_to_the_window_doesnt_bring_typing_back() {
        let (mut e, front) = typing_in_a_window();
        e.set_focus(&Focus { window: 2, ..front.clone() });
        assert!(e.set_focus(&front).is_empty());
        assert!(!e.typing_open());
    }

    #[test]
    fn with_no_typing_open_another_window_of_the_app_is_no_news() {
        let mut e = engine();
        let front = Focus { window: 1, ..at("Code.exe", "one", None) };
        e.set_focus(&front);
        assert!(e.set_focus(&Focus { window: 2, ..front }).is_empty());
    }

    #[test]
    fn typing_from_the_dial() {
        let mut e = engine();
        // System wheel → Type.
        e.on_input(C::SideLeftLower, true, 0);
        e.on_input(C::KnobRight, true, 100);
        e.on_input(C::KnobRight, true, 200);
        e.on_input(C::KnobRight, true, 300);
        let fx = e.on_input(C::SideLeftLower, false, 500);
        assert!(matches!(&fx[1], Effect::Wheel(v) if v.typing.is_some()), "{fx:?}");
        // Keys put letters in; the word goes into the app with Space (on release).
        for (n, key) in [C::SideRightUpper, C::TopMiddle, C::TopLeft].into_iter().enumerate() {
            let t = 600 + n as u64 * 200;
            assert!(runs(&e.on_input(key, true, t)).is_empty());
            e.on_input(key, false, t + 80);
        }
        let fx = e.on_input(C::SideLeftUpper, true, 1300);
        assert!(matches!(fx.last(), Some(Effect::Wheel(v)) if v.typing.as_ref().is_some_and(|t| t.word == "The")), "{fx:?}");
        assert_eq!(runs(&e.on_input(C::SideLeftUpper, false, 1400)), vec![Action::Text("The ".into())]);
        // Delete straight after takes it back out.
        assert_eq!(runs(&e.on_input(C::SideLeftLower, true, 1500)), vec![Action::Keys(vec![0x08]); 4]);
        e.on_input(C::SideLeftLower, false, 1550);
        // Holding Space is Enter, which ends typing and keeps what it learned.
        e.on_input(C::SideLeftUpper, true, 1600);
        let fx = e.tick(2300);
        assert_eq!(runs(&fx), vec![Action::Text("The".into()), Action::Keys(vec![0x0D])]);
        assert_eq!(fx.last(), Some(&Effect::WheelClosed));
        assert!(e.take_typing_memory().is_some_and(|m| m.counts.get("the") == Some(&1)));
        // The address bar opens with typing ready; left alone, it closes.
        e.set_focus(&at("zen.exe", "docs", None));
        let fx = e.on_input(C::TopMiddle, true, 3000);
        assert_eq!(runs(&fx), vec![keys("ctrl+l")]);
        assert!(matches!(&fx[1], Effect::Wheel(v) if v.typing.is_some()));
        assert_eq!(e.tick(3000 + typing::IDLE_MS), vec![Effect::WheelClosed]);
    }

    #[test]
    fn a_reload_closes_what_was_open_but_keeps_typing() {
        let mut e = engine();
        e.on_input(C::SideLeftLower, true, 0);
        e.on_input(C::SideLeftLower, false, 100);
        assert_eq!(e.set_config(Config::defaults()), vec![Effect::WheelClosed]);
        // Typing carries on with what it had.
        e.on_input(C::SideLeftLower, true, 1000);
        for t in [1100, 1200, 1300] {
            e.on_input(C::KnobRight, true, t);
        }
        e.on_input(C::SideLeftLower, false, 1500);
        e.on_input(C::TopRight, true, 1600);
        e.on_input(C::TopRight, false, 1650);
        assert!(e.set_config(Config::defaults()).is_empty());
        assert!(e.typing_open());
    }

    #[test]
    fn a_lost_dial_lets_go_of_what_it_held() {
        let mut e = engine();
        // A wheel held open (and turned) closes without choosing.
        e.on_input(C::SideLeftLower, true, 0);
        e.on_input(C::KnobRight, true, 100);
        assert_eq!(e.dial_lost(), vec![Effect::WheelClosed]);
        assert_eq!(e.next_deadline(), None);
        // In typing, a Space whose release never comes is not Enter.
        e.on_input(C::SideLeftLower, true, 1000);
        for t in [1100, 1200, 1300] {
            e.on_input(C::KnobRight, true, t);
        }
        e.on_input(C::SideLeftLower, false, 1500);
        e.on_input(C::SideLeftUpper, true, 1600);
        assert!(e.dial_lost().is_empty());
        assert!(runs(&e.tick(3000)).is_empty());
        assert!(e.typing_open());
    }

    #[test]
    fn every_stop_on_every_wheel_can_be_pointed_at() {
        for slots in 2..=12 {
            for slot in 0..slots {
                let deg = (-90.0 + slot as f32 * 360.0 / slots as f32).to_radians();
                let (x, y) = (deg.cos() * 100.0, deg.sin() * 100.0);
                assert_eq!(slot_at(x, y, slots), slot, "{slot} of {slots}");
                // Nearly half a stop off either way is still that stop.
                for off in [-0.45, 0.45] {
                    let near = deg + off * (360.0 / slots as f32).to_radians();
                    assert_eq!(slot_at(near.cos(), near.sin(), slots), slot, "{slot} of {slots}, off by {off}");
                }
            }
        }
    }

    fn mouse_wheel() -> Engine {
        let mut e = engine();
        e.on_input_from(Hand::Mouse, C::SideLeftLower, true, 0);
        e
    }

    fn index(e: &Engine) -> Option<usize> {
        e.wheel.as_ref().and_then(|w| w.index)
    }

    #[test]
    fn a_flick_lands_on_the_item_it_points_at_and_letting_go_closes_the_wheel() {
        let mut e = mouse_wheel();
        let n = e.wheel.as_ref().unwrap().items.len();
        let want = slot_at(100.0, 0.0, n + 1) - 1;
        let out = e.aim(100.0, 0.0, 50);
        assert_eq!(index(&e), Some(want));
        assert!(out.iter().any(|o| matches!(o, Effect::Wheel(_))));
        e.on_input_from(Hand::Mouse, C::SideLeftLower, false, 80);
        assert!(e.wheel.is_none() || e.wheel.as_ref().unwrap().opened_by.is_none(), "the held wheel has gone");
    }

    #[test]
    fn a_small_move_points_at_nothing_and_coming_back_cancels() {
        let mut e = mouse_wheel();
        assert!(e.aim(6.0, -9.0, 20).is_empty());
        assert_eq!(index(&e), None);
        e.aim(100.0, 0.0, 40);
        assert!(index(&e).is_some());
        e.aim(4.0, 2.0, 60);
        assert_eq!(index(&e), None);
        let out = e.on_input_from(Hand::Mouse, C::SideLeftLower, false, 400);
        assert!(runs(&out).is_empty(), "the middle runs nothing: {out:?}");
        assert!(e.wheel.is_none());
    }

    #[test]
    fn the_highlight_does_not_flicker_on_the_edge_between_two_items() {
        let mut e = mouse_wheel();
        let n = e.wheel.as_ref().unwrap().items.len();
        let step = 360.0 / (n + 1) as f32;
        let at = |slot: usize, off: f32| {
            let deg = (-90.0 + slot as f32 * step + off).to_radians();
            (deg.cos() * 100.0, deg.sin() * 100.0)
        };
        let (x, y) = at(2, 0.0);
        e.aim(x, y, 10);
        assert_eq!(index(&e), Some(1));
        // Just over the line into the next stop stays put.
        let (x, y) = at(2, step / 2.0 + 1.0);
        assert!(e.aim(x, y, 20).is_empty());
        assert_eq!(index(&e), Some(1));
        // Well into it moves.
        let (x, y) = at(3, 0.0);
        e.aim(x, y, 30);
        assert_eq!(index(&e), Some(2));
    }

    #[test]
    fn aiming_is_for_hands_with_a_pointer_and_keeps_a_wheel_awake() {
        let mut e = engine();
        e.on_input(C::SideLeftLower, true, 0);
        assert!(e.aim(100.0, 0.0, 10).is_empty(), "the dial doesn't aim");
        assert_eq!(index(&e), None);
        assert!(!e.view(10).unwrap().pointer);
        let mut e = mouse_wheel();
        assert!(e.view(10).unwrap().pointer);
        e.on_input_from(Hand::Mouse, C::SideLeftLower, false, 100);
        let idle = e.config.settings.wheel_idle_ms;
        assert!(e.wheel.as_ref().unwrap().sticky);
        e.aim(100.0, 0.0, idle);
        assert!(e.tick(idle + 50).is_empty(), "still aiming");
        assert!(e.wheel.is_some());
    }

    fn wheel_title(e: &Engine) -> String {
        e.wheel.as_ref().map(|w| w.name.clone()).unwrap_or_default()
    }

    #[test]
    fn a_right_click_goes_round_the_three_wheels_and_each_stays_open() {
        let mut e = mouse_wheel();
        assert_eq!(wheel_title(&e), "system");
        for (at, name) in [(100, "app"), (200, "keys"), (300, "system")] {
            let out = e.swap_wheel(Hand::Mouse, at);
            assert!(out.iter().any(|o| matches!(o, Effect::Wheel(_))), "{out:?}");
            assert_eq!(wheel_title(&e), name);
            assert!(e.wheel.as_ref().unwrap().sticky);
            assert!(e.aiming());
        }
    }

    #[test]
    fn a_wheel_from_a_mouse_button_held_down_works_as_the_dials_does() {
        let mut e = engine();
        let wheel: Binding = Binding::Item(Item { target: Target::Wheel("tools".into()), label: None, icon: None, feel: None, confirm: false, view: None, off: None, only: false, why: None });
        let Binding::Item(item) = wheel else { unreachable!() };
        e.on_bound(Hand::Mouse, &item, true, 0);
        assert_eq!(wheel_title(&e), "tools");
        assert!(e.wheel.as_ref().unwrap().held.is_some());
        // Let go unmoved, after long enough: gone, and nothing ran.
        let out = e.on_bound(Hand::Mouse, &item, false, 1000);
        assert!(runs(&out).is_empty());
        assert!(e.wheel.is_none());
        // Tapped, it stays.
        e.on_bound(Hand::Mouse, &item, true, 2000);
        e.on_bound(Hand::Mouse, &item, false, 2050);
        assert!(e.wheel.as_ref().unwrap().sticky);
        // The same key again puts it away.
        e.on_bound(Hand::Mouse, &item, true, 2200);
        assert!(e.wheel.is_none());
    }

    #[test]
    fn a_mapped_key_can_run_an_action() {
        let mut e = engine();
        let item = Item { target: Target::Action(Action::parse("keys:ctrl+c").unwrap()), label: Some("Copy".into()), icon: None, feel: None, confirm: false, view: None, off: None, only: false, why: None };
        let out = e.on_bound(Hand::Keyboard, &item, true, 0);
        assert_eq!(runs(&out).len(), 1, "{out:?}");
        assert!(runs(&e.on_bound(Hand::Keyboard, &item, false, 10)).is_empty());
    }

    #[test]
    fn the_keys_wheel_holds_what_the_dials_keys_do_in_the_app_in_front() {
        let mut e = engine();
        let mut out = Vec::new();
        e.hand = Hand::Keyboard;
        e.open_wheel("keys", None, 0, &mut out);
        let view = e.view(0).unwrap();
        assert!(view.pointer);
        let layout = e.layout().unwrap();
        let want = layout.top_left.as_ref().unwrap();
        assert!(view.items.iter().any(|i| i.label == e.resolve_item(want, layout, e.app()).unwrap().label), "{:?}", view.items);
        assert!(!view.items.iter().any(|i| i.label == "System wheel"), "the wheels aren't on it");
    }

    #[test]
    fn keys_are_only_taken_while_another_hand_has_something_open() {
        let mut e = engine();
        assert!(!e.modal());
        e.on_input_from(Hand::Keyboard, C::SideLeftLower, true, 0);
        e.on_input_from(Hand::Keyboard, C::SideLeftLower, false, 10);
        assert!(e.modal());
        e.on_input_from(Hand::Keyboard, C::SideLeftLower, true, 20);
        assert!(!e.modal());
        // The dial's wheel leaves the keyboard alone.
        e.on_input(C::SideLeftLower, true, 30);
        assert!(!e.modal());
    }

    fn mapped() -> Engine {
        let text = r#"
            [controls.map]
            "ctrl+alt+j" = "keys:ctrl+c"
            "ctrl+alt+l" = "keys:ctrl+v"
            [contexts.work.controls]
            "ctrl+alt+j" = "none"
            [[app]]
            name = "Notes"
            match = { exe = "notes.exe" }
            context = "work"
            controls = { "ctrl+alt+l" = "knob_click", "ctrl+alt+u" = "wheel:tools" }
        "#;
        Engine::new(Config::parse(text).unwrap())
    }

    #[test]
    fn a_context_and_an_app_can_change_a_mapping_and_only_while_in_front() {
        let mut e = mapped();
        e.set_focus(&Focus { exe: "other.exe".into(), ..Default::default() });
        let map = e.bindings();
        assert!(map.contains_key("ctrl+alt+l"));
        assert!(!map.contains_key("ctrl+alt+u"));
        e.set_focus(&Focus { exe: "notes.exe".into(), ..Default::default() });
        let map = e.bindings();
        assert!(!map.contains_key("ctrl+alt+j"), "none frees the key here");
        assert_eq!(map.get("ctrl+alt+l"), Some(&Binding::Control(C::KnobPress)));
        assert!(map.contains_key("ctrl+alt+u"));
    }

    #[test]
    fn a_built_in_key_is_one_nobody_changed_anywhere() {
        let mut e = Engine::new(Config::parse("[controls.map]\n\"ctrl+alt+shift+a\" = \"wheel:tools\"\n[[app]]\nname = \"Notes\"\nmatch = { exe = \"notes.exe\" }\ncontrols = { \"ctrl+alt+shift+d\" = \"knob_click\" }\n").unwrap());
        e.set_focus(&Focus { exe: "other.exe".into(), ..Default::default() });
        assert!(e.built_in_key("ctrl+alt+shift+space"));
        assert!(e.built_in_key("ctrl+alt+shift+d"));
        assert!(!e.built_in_key("ctrl+alt+shift+a"), "set in your file");
        assert!(!e.built_in_key("ctrl+alt+j"), "not a key Project Night Sky has");
        e.set_focus(&Focus { exe: "notes.exe".into(), ..Default::default() });
        assert!(!e.built_in_key("ctrl+alt+shift+d"), "an app's own is yours");
    }

    #[test]
    fn nothing_mapped_to_none_is_ever_handed_out() {
        let e = engine();
        assert!(e.bindings().values().all(|b| !b.is_none()));
    }

    #[test]
    fn a_ring_that_turns_under_a_marker_is_scrolled_not_aimed_at() {
        let mut e = engine();
        e.hand = Hand::Mouse;
        e.open_ring("Layouts".into(), vec![Choice::new("A".into(), "a".into(), ItemKind::Run(Action::None), false)], true, 0, &mut Vec::new());
        assert!(!e.aiming());
        assert!(e.aim(100.0, 0.0, 10).is_empty());
        assert!(e.view(10).unwrap().pointer, "it still takes the pointer's clicks and scrolling");
    }

    #[test]
    fn it_knows_which_mappings_open_a_wheel() {
        let e = engine();
        assert!(e.opens_wheel(&Binding::Control(C::SideLeftLower)));
        assert!(!e.opens_wheel(&Binding::Control(C::TopRight)));
        assert!(!e.opens_wheel(&Binding::Control(C::KnobLeft)));
        let wheel = Item { target: Target::Wheel("tools".into()), label: None, icon: None, feel: None, confirm: false, view: None, off: None, only: false, why: None };
        assert!(e.opens_wheel(&Binding::Item(wheel)));
    }

    #[test]
    fn a_lost_dial_leaves_alone_what_another_hand_is_holding() {
        let mut e = engine();
        e.on_input_from(Hand::Mouse, C::SideLeftLower, true, 0);
        assert!(e.dial_lost().is_empty());
        assert!(e.holds_dial());
        // Its key still comes up, so nothing is left stuck open.
        let out = e.on_input_from(Hand::Mouse, C::SideLeftLower, false, 2000);
        assert!(out.contains(&Effect::WheelClosed), "{out:?}");
    }

    #[test]
    fn only_the_dial_has_the_held_key_way_out() {
        let mut e = engine();
        let long = e.config.settings.panic_hold_ms + 1000;
        e.on_input_from(Hand::Mouse, C::SideLeftLower, true, 0);
        assert_eq!(e.next_deadline(), None);
        assert!(e.tick(long).is_empty(), "a mouse button held down is only a wheel left open");
        assert!(e.holds_dial());
        let mut e = engine();
        e.on_input(C::SideLeftLower, true, 0);
        assert!(e.tick(long).contains(&Effect::HandBack));
    }

    #[test]
    fn the_pointer_moves_both_ways_and_clicks() {
        let mut e = engine();
        let r = Resolved { target: Target::Turn(Action::None, Action::None), label: "Pointer".into(), icon: "pointer".into(), feel: 220, confirm: false };
        let mut out = Vec::new();
        e.start_adjust(&r, Action::Pointer { dx: -14, dy: 0 }, Action::Pointer { dx: 14, dy: 0 }, true, 0, &mut out);
        assert_eq!(runs(&e.on_input(C::KnobRight, true, 100)), vec![Action::Pointer { dx: 14, dy: 0 }]);
        assert_eq!(runs(&e.on_input(C::KnobPressRight, true, 300)), vec![Action::Pointer { dx: 0, dy: 14 }]);
        assert_eq!(runs(&e.on_input(C::KnobPress, true, 500)), vec![Action::Click { right: false }]);
        // Still the pointer after a click, and after a long rest; a key ends it.
        assert_eq!(runs(&e.on_input(C::KnobLeft, true, 700)), vec![Action::Pointer { dx: -14, dy: 0 }]);
        assert!(e.tick(700 + 600_000).is_empty());
        assert!(e.on_input(C::TopLeft, true, 700_000).contains(&Effect::AdjustClosed));
    }

    /// Tabs picked from the browser's App wheel, in window 7.
    fn tabs_in_zen() -> Engine {
        let mut e = engine();
        e.set_focus(&Focus { window: 7, ..at("zen.exe", "Notes - Zen Browser", None) });
        let r = Resolved { target: Target::Turn(Action::None, Action::None), label: "Tabs".into(), icon: "next_tab".into(), feel: 200, confirm: false };
        let mut out = Vec::new();
        e.start_adjust(&r, keys("ctrl+pageup"), keys("ctrl+pagedown"), false, 0, &mut out);
        assert!(matches!(out[0], Effect::Adjusting { .. }), "{out:?}");
        e
    }

    #[test]
    fn a_dial_function_has_no_timer() {
        let mut e = tabs_in_zen();
        assert_eq!(e.next_deadline(), None);
        assert!(e.tick(3_000).is_empty() && e.tick(3_600_000).is_empty());
        assert_eq!(runs(&e.on_input(C::KnobRight, true, 3_600_000)), vec![keys("ctrl+pagedown")]);
        // Set a time and it goes back after it, as before.
        let mut config = Config::defaults();
        config.settings.adjust_idle_ms = 3000;
        let mut e = Engine::new(config);
        let r = Resolved { target: Target::Turn(Action::None, Action::None), label: "Zoom".into(), icon: "zoom".into(), feel: 200, confirm: false };
        e.start_adjust(&r, keys("ctrl+minus"), keys("ctrl+equals"), false, 0, &mut Vec::new());
        e.on_input(C::KnobRight, true, 1000);
        assert!(e.tick(3999).is_empty());
        assert_eq!(e.tick(4000), vec![Effect::AdjustClosed]);
    }

    #[test]
    fn the_focus_timer_still_starts_by_itself() {
        let mut e = engine();
        let r = Resolved { target: Target::Turn(Action::None, Action::None), label: "Timer".into(), icon: "timer".into(), feel: 200, confirm: false };
        e.start_adjust(&r, Action::Timer(-5), Action::Timer(5), true, 0, &mut Vec::new());
        e.on_input(C::KnobRight, true, 500);
        assert!(e.tick(500 + TIMER_START_MS - 1).is_empty());
        assert_eq!(e.tick(500 + TIMER_START_MS), vec![Effect::AdjustClosed]);
    }

    #[test]
    fn the_app_wheel_says_whose_it_is_and_what_kind() {
        let mut e = engine();
        e.set_focus(&Focus { program: "Snipping Tool".into(), ..at("SnippingTool.exe", "Snipping Tool", None) });
        assert_eq!(e.app_wheel_title(), "Snipping Tool · Work");
        e.set_focus(&Focus { program: "Zen Browser".into(), ..at("zen.exe", "Notes - Zen Browser", None) });
        assert_eq!(e.app_wheel_title(), "Zen Browser · Browser");
        e.set_focus(&Focus { program: "Zen Browser".into(), ..at("zen.exe", "A song - YouTube - Zen Browser", Some(Context::Video)) });
        assert_eq!(e.app_wheel_title(), "YouTube · Video");
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
        assert_eq!(view.title, "YouTube · Video");
        // A program with no name of its own: only the kind.
        let mut e = engine();
        e.set_focus(&at("x.exe", "x", None));
        assert_eq!(e.app_wheel_title(), "Work");
    }

    /// Whatever is in front, its App wheel is worth opening: no short wheels,
    /// and a playing web page keeps Tabs one notch left.
    #[test]
    fn every_app_wheel_is_full() {
        let cases = [
            ("notepad.exe", "notes", None),
            ("SnippingTool.exe", "Snipping Tool", None),
            ("mpc-hc64.exe", "film", Some(Context::Video)),
            ("vlc.exe", "film", Some(Context::Video)),
            ("Plex.exe", "film", Some(Context::Video)),
            ("Spotify.exe", "song", Some(Context::Music)),
            ("foobar2000.exe", "song", Some(Context::Music)),
            ("zen.exe", "Some song - Spotify - Zen Browser", Some(Context::Music)),
            ("zen.exe", "A film - Netflix - Zen Browser", Some(Context::Video)),
            ("zen.exe", "Something - Zen Browser", Some(Context::Music)),
            ("zen.exe", "Notes - Zen Browser", None),
            ("zen.exe", "A talk - YouTube - Zen Browser", Some(Context::Video)),
            ("zen.exe", "A talk - YouTube - Zen Browser", Some(Context::Music)),
            ("explorer.exe", "Downloads", None),
            ("claude.exe", "Claude", None),
            ("app.exe", "Venuta", Some(Context::Music)),
            ("AppleMusic.exe", "Apple Music", Some(Context::Music)),
            ("zen.exe", "A song - YouTube Music - Zen Browser", Some(Context::Music)),
            ("zen.exe", "Spotify - Web Player - Zen Browser", Some(Context::Music)),
            ("zen.exe", "A track - SoundCloud - Zen Browser", Some(Context::Music)),
            ("zen.exe", "A film - Prime Video - Zen Browser", Some(Context::Video)),
            ("zen.exe", "A stream - Twitch - Zen Browser", Some(Context::Video)),
            ("mpv.exe", "film", Some(Context::Video)),
            ("mpc-be64.exe", "film", Some(Context::Video)),
            ("stremio.exe", "film", Some(Context::Video)),
        ];
        for (exe, title, playing) in cases {
            let mut e = engine();
            e.set_focus(&at(exe, title, playing));
            let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!("{exe}") };
            let labels: Vec<&str> = view.items.iter().map(|i| i.label.as_str()).collect();
            println!("{} | {labels:?}", view.title);
            assert!(labels.len() >= 7, "{exe} {title}: {labels:?}");
            assert!(view.items.iter().all(|i| i.enabled), "{exe} {title}: {labels:?}");
            if exe == "zen.exe" && playing.is_some() {
                assert_eq!(labels.last(), Some(&"Tabs"), "{title}: {labels:?}");
            }
        }
    }

    #[test]
    fn a_view_that_is_on_is_marked_and_named_on_its_slot() {
        let mut config = Config::parse(
            r#"
[wheels.views]
title = "View"
items = [{ do = "keys:t", label = "Theater", icon = "theater", view = "theater" },
         { do = "keys:f", label = "Full screen", icon = "fullscreen", view = "fullscreen" }]
"#,
        )
        .unwrap();
        config.contexts = Config::defaults().contexts;
        let slot = Item { target: Target::Wheel("views".into()), label: Some("View".into()), icon: None, feel: None, confirm: false, view: None, off: None, only: false, why: None };
        config.contexts.get_mut(&Context::Work).unwrap().wheel = vec![slot, Item { target: Target::Intent("zoom".into()), label: None, icon: None, feel: None, confirm: false, view: None, off: None, only: false, why: None }];
        let mut e = Engine::new(config);
        e.set_focus(&Focus { views: vec!["fullscreen".into()], ..at("x.exe", "x", None) });
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
        assert_eq!((view.items[0].label.as_str(), view.items[0].detail.as_str()), ("View", "Full screen"));
        // Into the ring: the view that's on is marked, the other isn't.
        e.on_input(C::KnobRight, true, 100);
        let fx = e.on_input(C::SideRightLower, false, 400);
        let Effect::Wheel(ring) = &fx[1] else { panic!("{fx:?}") };
        assert_eq!(ring.items.iter().map(|i| (i.label.as_str(), i.active)).collect::<Vec<_>>(), [("Theater", false), ("Full screen", true)]);
        // Nothing on: the slot says nothing.
        let mut e2 = Engine::new(e.config().clone());
        e2.set_focus(&at("x.exe", "x", None));
        let Effect::Wheel(view) = &e2.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
        assert_eq!(view.items[0].detail, "");
    }

    #[test]
    fn an_app_can_be_known_by_its_window_class() {
        let mut config = Config::defaults();
        config.apps.insert(
            0,
            Config::parse("[[app]]\nname = \"Pop-out\"\nmatch = { exe = \"zen.exe\", class = \"MozillaDialogClass\", title = \"Picture-in-Picture\" }\ncontext = \"video\"\n").unwrap().apps.remove(0),
        );
        let mut e = Engine::new(config);
        e.set_focus(&Focus { class: "MozillaDialogClass".into(), ..at("zen.exe", "Picture-in-Picture", None) });
        assert_eq!(e.profile_name(), "Pop-out");
        e.set_focus(&Focus { class: "MozillaWindowClass".into(), ..at("zen.exe", "Picture-in-Picture", None) });
        assert_ne!(e.profile_name(), "Pop-out");
    }

    #[test]
    fn an_app_can_be_known_as_a_pop_out() {
        let mut config = Config::defaults();
        config.apps.insert(0, Config::parse("[[app]]
name = \"Floating\"
match = { exe = \"chrome.exe\", pop_out = \"video\" }
context = \"video\"
").unwrap().apps.remove(0));
        let mut e = Engine::new(config);
        // The daemon says which windows are pop-outs: the title can't (a page
        // pop-out has its page's).
        e.set_focus(&Focus { pop_out: "video".into(), ..at("chrome.exe", "Picture in picture", None) });
        assert_eq!(e.profile_name(), "Floating");
        e.set_focus(&Focus { pop_out: "page".into(), ..at("chrome.exe", "Picture in picture", None) });
        assert_ne!(e.profile_name(), "Floating");
        e.set_focus(&at("chrome.exe", "Picture in picture", None));
        assert_ne!(e.profile_name(), "Floating");
    }

    #[test]
    fn youtubes_view_slot_names_the_view_on_and_marks_it() {
        let mut e = engine();
        e.set_focus(&Focus { views: vec!["pip".into()], ..at("zen.exe", "A talk - YouTube - Zen Browser", Some(Context::Video)) });
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
        assert_eq!((view.items[1].label.as_str(), view.items[1].detail.as_str()), ("View", "Pop out"));
        e.on_input(C::KnobRight, true, 100);
        e.on_input(C::KnobRight, true, 300);
        let fx = e.on_input(C::SideRightLower, false, 600);
        let Effect::Wheel(ring) = &fx[1] else { panic!("{fx:?}") };
        assert_eq!(ring.title, "View");
        assert_eq!(ring.items.iter().map(|i| (i.label.as_str(), i.active)).collect::<Vec<_>>(), [("Full screen", false), ("Theater", false), ("Mini player", false), ("Pop out", true)]);
        // A desktop player's only view stands in for the slot, marked while on.
        let mut e = engine();
        e.set_focus(&Focus { views: vec!["fullscreen".into()], ..at("mpc-hc64.exe", "film", None) });
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
        assert!(view.items.iter().any(|i| i.label == "Full screen" && i.active), "{:?}", view.items);
    }

    #[test]
    fn venutas_views_are_marked_and_big_screen_lyrics_close_on_escape() {
        let mut e = engine();
        e.set_focus(&at("app.exe", "Venuta", Some(Context::Music)));
        assert_eq!(e.app_views().map(|v| v.len()), Some(3));
        e.set_focus(&Focus { views: vec!["mini".into()], ..at("app.exe", "Venuta", Some(Context::Music)) });
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
        assert_eq!((view.items[2].label.as_str(), view.items[2].detail.as_str()), ("View", "Mini player"));
        e.on_input(C::SideRightLower, true, 100);
        // Big screen lyrics on: its item closes them with Esc.
        e.set_focus(&Focus { views: vec!["fullscreen".into()], ..at("app.exe", "Venuta lyrics", Some(Context::Music)) });
        e.on_input(C::SideRightLower, true, 1000);
        for t in [1100, 1200, 1300] {
            e.on_input(C::KnobRight, true, t);
        }
        let fx = e.on_input(C::SideRightLower, false, 1500);
        let Effect::Wheel(ring) = &fx[1] else { panic!("{fx:?}") };
        assert_eq!(ring.items.iter().map(|i| (i.label.as_str(), i.active)).collect::<Vec<_>>(), [("Big screen lyrics", true), ("Mini player", false), ("Desktop lyrics", false)]);
        e.on_input(C::KnobRight, true, 1700);
        assert_eq!(runs(&e.on_input(C::KnobPress, true, 1900)), vec![keys("escape")]);
    }

    #[test]
    fn the_bridge_marks_youtube_and_skip_ad_comes_only_with_an_ad() {
        let ring = |views: Vec<&str>| {
            let mut e = engine();
            e.set_focus(&Focus { views: views.iter().map(|v| v.to_string()).collect(), ..at("zen.exe", "A talk - YouTube - Zen Browser", Some(Context::Video)) });
            let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
            let captions_on = view.items[0].active;
            e.on_input(C::KnobRight, true, 100);
            e.on_input(C::KnobRight, true, 300);
            let fx = e.on_input(C::SideRightLower, false, 600);
            let Effect::Wheel(ring) = &fx[1] else { panic!("{fx:?}") };
            (captions_on, ring.items.iter().map(|i| (i.label.clone(), i.active)).collect::<Vec<_>>())
        };
        let (captions, items) = ring(vec!["theater", "captions"]);
        assert!(captions);
        assert_eq!(items.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(), ["Full screen", "Theater", "Mini player", "Pop out"]);
        assert!(items.iter().any(|(l, on)| l == "Theater" && *on));
        // While an ad plays, Skip ad comes first; its neighbours keep their order.
        let (_, items) = ring(vec!["ad"]);
        assert_eq!(items.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(), ["Skip ad", "Full screen", "Theater", "Mini player", "Pop out"]);
        assert!(!items[0].1, "Skip ad isn't a view that's on");
    }

    #[test]
    fn shorts_have_a_wheel_of_their_own_with_the_bridge() {
        let mut e = engine();
        e.set_focus(&Focus { url: "www.youtube.com/shorts/abc".into(), ..at("zen.exe", "A short - YouTube - Zen Browser", Some(Context::Video)) });
        assert_eq!(e.app_wheel_title(), "YouTube Shorts · Video");
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
        let labels: Vec<&str> = view.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Mute", "Captions", "Page back", "Refresh", "Spaces", "Page forward", "Shorts", "Tabs"]);
    }

    #[test]
    fn a_popped_out_video_has_its_own_wheel() {
        for title in ["Picture-in-Picture", "Bild-im-Bild"] {
            let mut e = engine();
            e.set_focus(&Focus { class: "MozillaDialogClass".into(), ..at("zen.exe", title, None) });
            assert_eq!(e.app_wheel_title(), "Pop-out · Video", "{title}");
            let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
            let labels: Vec<&str> = view.items.iter().map(|i| i.label.as_str()).collect();
            assert_eq!(labels, ["Play / pause", "Back to tab", "Close", "Full screen", "Sound off / on", "Scrub", "Video volume", "Speed"]);
        }
        // The browser's own window is still the browser.
        let mut e = engine();
        e.set_focus(&Focus { class: "MozillaWindowClass".into(), ..at("zen.exe", "Notes - Zen Browser", None) });
        assert_eq!(e.app_wheel_title(), "Browser");
    }

    #[test]
    fn a_chromium_pop_out_keeps_zens_places_and_says_what_it_cant_do() {
        // Chrome's video pop-out: known from its window (the daemon says
        // pop_out), whatever its title says.
        let mut e = engine();
        e.set_focus(&Focus { class: "Chrome_WidgetWin_1".into(), pop_out: "video".into(), ..at("chrome.exe", "Picture in picture", None) });
        assert_eq!(e.app_wheel_title(), "Picture in picture · Video");
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
        let items: Vec<(&str, bool)> = view.items.iter().map(|i| (i.label.as_str(), i.enabled)).collect();
        // Zen's pop-out's eight places; what Chrome's can't do is greyed there.
        assert_eq!(
            items,
            [("Play / pause", true), ("Back to tab", true), ("Close", true), ("Full screen", false), ("Sound off / on", false), ("Scrub", true), ("Video volume", false), ("Speed", false)]
        );
        assert_eq!(view.items[3].detail, "No full screen in this pop-out");
        // Choosing a greyed one says why on the island, and runs nothing.
        for t in [100, 200, 300, 400] {
            e.on_input(C::KnobRight, true, t);
        }
        let fx = e.on_input(C::SideRightLower, false, 600);
        assert!(fx.contains(&Effect::NotNow { label: "Full screen".into(), reason: "No full screen in this pop-out".into() }), "{fx:?}");
        assert!(runs(&fx).is_empty(), "{fx:?}");
        // Back to tab and Close press the pop-out's own buttons.
        e.on_input(C::SideRightLower, true, 1000);
        for t in [1100, 1200] {
            e.on_input(C::KnobRight, true, t);
        }
        assert_eq!(runs(&e.on_input(C::SideRightLower, false, 1500)), vec![Action::Window(crate::action::WindowOp::BackToTab)]);
        e.on_input(C::SideRightLower, true, 2000);
        for t in [2100, 2200, 2300] {
            e.on_input(C::KnobRight, true, t);
        }
        assert_eq!(runs(&e.on_input(C::SideRightLower, false, 2500)), vec![Action::Window(crate::action::WindowOp::ClosePopOut)]);
        // Zen's own pop-out keeps its wheel.
        let mut e = engine();
        e.set_focus(&Focus { class: "MozillaDialogClass".into(), pop_out: "video".into(), ..at("zen.exe", "Picture-in-Picture", None) });
        assert_eq!(e.app_wheel_title(), "Pop-out · Video");
    }

    #[test]
    fn a_page_pop_out_is_its_own_window_not_its_page() {
        // A page's pop-out takes its page's title, here YouTube's.
        let mut e = engine();
        e.set_focus(&Focus { class: "Chrome_WidgetWin_1".into(), pop_out: "page".into(), ..at("msedge.exe", "A talk - YouTube", Some(Context::Video)) });
        assert_eq!(e.app_wheel_title(), "Page pop-out · Video");
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
        let items: Vec<(&str, bool)> = view.items.iter().map(|i| (i.label.as_str(), i.enabled)).collect();
        assert_eq!(&items[..3], [("Play / pause", false), ("Back to tab", true), ("Close", true)]);
        assert!(items[3..].iter().all(|(_, on)| !on), "{items:?}");
        assert_eq!(items.len(), 8);
        // The media controls would reach whichever tab last started to play,
        // not the pop-out's video: Play / pause says so and runs nothing.
        assert_eq!(view.items[0].detail, "A page's pop-out: use its own buttons");
        e.on_input(C::KnobRight, true, 100);
        let fx = e.on_input(C::SideRightLower, false, 600);
        assert!(fx.contains(&Effect::NotNow { label: "Play / pause".into(), reason: "A page's pop-out: use its own buttons".into() }), "{fx:?}");
        assert!(runs(&fx).is_empty(), "{fx:?}");
        // The browser's own window, titled like a pop-out, is still the browser.
        let mut e = engine();
        e.set_focus(&Focus { class: "Chrome_WidgetWin_1".into(), ..at("chrome.exe", "Picture in picture tips - Google Chrome", None) });
        assert_eq!(e.app_wheel_title(), "Browser");
    }

    /// What each item of the Browser wheel does in this browser, in its order.
    #[derive(Debug, PartialEq)]
    enum Does {
        Press(Action),
        Turn(Action, Action),
        Greyed(String),
    }

    fn browser_wheel(exe: &str) -> Vec<(String, Does)> {
        let mut e = engine();
        e.set_focus(&at(exe, "Notes", None));
        assert_eq!(e.app_wheel_title(), "Browser", "{exe}");
        let layout = e.layout().unwrap();
        let does = |c: Choice| match c.kind {
            ItemKind::Run(a) => Does::Press(a),
            ItemKind::Adjust(l, r, _) => Does::Turn(l, r),
            ItemKind::Unavailable => Does::Greyed(c.detail),
            other => panic!("{other:?}"),
        };
        layout.wheel.iter().filter_map(|i| e.choice_of(i, layout, e.app())).map(|c| (c.label.clone(), does(c))).collect()
    }

    fn press(combo: &str) -> Does {
        Does::Press(keys(combo))
    }

    fn turn(left: &str, right: &str) -> Does {
        Does::Turn(keys(left), keys(right))
    }

    fn greyed(why: &str) -> Does {
        Does::Greyed(why.into())
    }

    fn wheel_of(items: Vec<(&str, Does)>) -> Vec<(String, Does)> {
        items.into_iter().map(|(l, d)| (l.to_string(), d)).collect()
    }

    #[test]
    fn zens_browser_wheel_keeps_zens_keys() {
        let zen = wheel_of(vec![
            ("Close tab", press("ctrl+w")),
            ("Reopen tab", press("ctrl+shift+t")),
            ("Refresh", press("f5")),
            ("New tab", press("ctrl+t")),
            ("Full screen", press("f11")),
            ("Zoom", turn("ctrl+minus", "ctrl+equals")),
            ("Spaces", turn("ctrl+alt+left", "ctrl+alt+right")),
            ("Pop out video", press("ctrl+shift+bracketright")),
            ("Reader view", press("f9")),
            ("Mute tab", press("ctrl+m")),
            ("Downloads", press("ctrl+j")),
            ("Bookmark", press("ctrl+d")),
            ("History", press("ctrl+h")),
            ("Split view", press("ctrl+alt+v")),
            ("Compact mode", press("ctrl+s")),
            ("Copy page link", press("ctrl+shift+c")),
            ("Page screenshot", press("ctrl+shift+s")),
            ("Find", press("ctrl+f")),
            ("Tabs", turn("ctrl+pageup", "ctrl+pagedown")),
        ]);
        assert_eq!(browser_wheel("zen.exe"), zen);
        // Firefox's are Zen's.
        assert_eq!(browser_wheel("firefox.exe"), zen);
    }

    /// Chrome's keys, from Chromium's accelerator_table.cc (Chrome 146) and
    /// Chrome's list of shortcuts: no Zen key that does something else here.
    #[test]
    fn chromes_browser_wheel_has_chromes_keys() {
        let chrome = wheel_of(vec![
            ("Close tab", press("ctrl+w")),
            ("Reopen tab", press("ctrl+shift+t")),
            ("Refresh", press("f5")),
            ("New tab", press("ctrl+t")),
            ("Full screen", press("f11")),
            ("Zoom", turn("ctrl+minus", "ctrl+equals")),
            ("Spaces", greyed("No key to switch spaces in this browser")),
            ("Pop out video", greyed("No pop-out key in this browser: use the video's own button")),
            ("Reader view", greyed("No reading-mode key in this browser")),
            ("Mute tab", greyed("No key mutes a tab in this browser: use the tab's speaker")),
            ("Downloads", press("ctrl+j")),
            ("Bookmark", press("ctrl+d")),
            ("History", press("ctrl+h")),
            ("Split view", press("alt+shift+n")),
            // Ctrl+S would save the page.
            ("Compact mode", greyed("No compact mode in this browser")),
            // Ctrl+Shift+C would open the inspector: the address bar copies it.
            ("Copy page link", Does::Press(Action::Steps(vec![keys("ctrl+l"), keys("ctrl+c"), keys("ctrl+f6")]))),
            ("Page screenshot", greyed("No screenshot key in this browser")),
            ("Find", press("ctrl+f")),
            ("Tabs", turn("ctrl+pageup", "ctrl+pagedown")),
        ]);
        assert_eq!(browser_wheel("chrome.exe"), chrome);
        // Greyed ones keep their places: the wheel is Zen's, item for item.
        let zen: Vec<String> = browser_wheel("zen.exe").into_iter().map(|(l, _)| l).collect();
        assert_eq!(chrome.iter().map(|(l, _)| l.clone()).collect::<Vec<_>>(), zen);
        // Zen's keys that do something else in Chromium are never pressed.
        for (label, does) in &chrome {
            for clash in ["ctrl+s", "ctrl+shift+c", "ctrl+alt+v"] {
                assert_ne!(does, &press(clash), "{label}");
            }
        }
    }

    /// Chrome's wheel with these items done this browser's way.
    fn chrome_but(changed: Vec<(&str, Does)>) -> Vec<(String, Does)> {
        let mut wheel = browser_wheel("chrome.exe");
        for (label, does) in changed {
            let item = wheel.iter_mut().find(|(l, _)| l == label).unwrap_or_else(|| panic!("{label}"));
            item.1 = does;
        }
        wheel
    }

    /// Edge's own list of shortcuts: F9 is Immersive Reader, Ctrl+M mutes the
    /// tab, and it lists no split screen key.
    #[test]
    fn edges_browser_wheel_has_edges_keys() {
        let edge = chrome_but(vec![
            ("Reader view", press("f9")),
            ("Mute tab", press("ctrl+m")),
            ("Split view", greyed("No split screen key in Edge")),
        ]);
        assert_eq!(browser_wheel("msedge.exe"), edge);
        assert_eq!(browser_wheel("MSEDGE.EXE"), edge);
    }

    /// brave-core's accelerator_table.cc: Shift+Alt+N is a Tor window there.
    #[test]
    fn braves_browser_wheel_has_braves_keys() {
        let brave = chrome_but(vec![
            ("Mute tab", press("ctrl+m")),
            ("Split view", press("ctrl+alt+t")),
            ("Page screenshot", press("ctrl+shift+s")),
        ]);
        assert_eq!(browser_wheel("brave.exe"), brave);
        assert!(brave.iter().all(|(_, d)| d != &press("alt+shift+n")));
    }

    /// Vivaldi's help pages: Downloads is Ctrl+Shift+D, workspaces go by
    /// number, tiling starts from selected tabs.
    #[test]
    fn vivaldis_browser_wheel_has_vivaldis_keys() {
        let vivaldi = chrome_but(vec![
            ("Downloads", press("ctrl+shift+d")),
            ("Spaces", greyed("Vivaldi goes to a workspace by its number: Ctrl+Shift+1, 2, 3")),
            ("Split view", greyed("No split key in Vivaldi: select tabs, then tile them")),
            ("Copy page link", greyed("No key copies the address in Vivaldi")),
        ]);
        assert_eq!(browser_wheel("vivaldi.exe"), vivaldi);
        // Opera has no keys of its own here: Chrome's.
        assert_eq!(browser_wheel("opera.exe"), browser_wheel("chrome.exe"));
    }

    #[test]
    fn a_browsers_own_keys_can_be_changed_in_your_file() {
        let config = Config::parse("[chromium.browser.edge]\nintents.split = \"keys:ctrl+shift+2\"\n").unwrap();
        assert!(config.ignored.is_empty(), "{:?}", config.ignored);
        let mut e = Engine::new(config);
        e.set_focus(&at("msedge.exe", "Notes", None));
        let layout = e.layout().unwrap();
        let split = layout.wheel.iter().filter_map(|i| e.choice_of(i, layout, e.app())).find(|c| c.label == "Split view").unwrap();
        assert_eq!(split.kind, ItemKind::Run(keys("ctrl+shift+2")));
        // The rest of Edge's stay.
        let reader = layout.wheel.iter().filter_map(|i| e.choice_of(i, layout, e.app())).find(|c| c.label == "Reader view").unwrap();
        assert_eq!(reader.kind, ItemKind::Run(keys("f9")));
    }

    #[test]
    fn chromium_has_no_pop_out_key_so_pop_out_says_so() {
        let ring = |exe: &str| {
            let mut e = engine();
            e.set_focus(&at(exe, "A talk - YouTube", Some(Context::Video)));
            e.on_input(C::SideRightLower, true, 0);
            e.on_input(C::KnobRight, true, 100);
            e.on_input(C::KnobRight, true, 300);
            let fx = e.on_input(C::SideRightLower, false, 600);
            let Effect::Wheel(ring) = &fx[1] else { panic!("{fx:?}") };
            let pop = ring.items.iter().find(|i| i.label == "Pop out").cloned().unwrap();
            (ring.items.len(), pop, e)
        };
        // In Zen it's Ctrl+Shift+].
        let (zen_len, pop, _) = ring("zen.exe");
        assert!(pop.enabled);
        // In Chrome it stays in its place, greyed, and says why.
        let (len, pop, mut e) = ring("chrome.exe");
        assert_eq!(len, zen_len);
        assert!(!pop.enabled);
        assert_eq!(pop.detail, "No pop-out key in this browser: use the video's own button");
        for t in [700, 800, 900, 1000] {
            e.on_input(C::KnobRight, true, t);
        }
        let fx = e.on_input(C::KnobPress, true, 1200);
        assert!(fx.iter().any(|f| matches!(f, Effect::NotNow { label, .. } if label == "Pop out")), "{fx:?}");
    }

    #[test]
    fn a_live_stream_says_it_has_no_speed() {
        let mut e = engine();
        e.set_focus(&Focus { window: 3, live: true, ..at("zen.exe", "A stream - YouTube", Some(Context::Video)) });
        let r = Resolved { target: Target::Turn(Action::None, Action::None), label: "Speed".into(), icon: "speed".into(), feel: 200, confirm: false };
        e.start_adjust(&r, keys("shift+comma"), keys("shift+period"), false, 0, &mut Vec::new());
        assert_eq!(e.on_input(C::KnobRight, true, 100), vec![Effect::NotNow { label: "Speed".into(), reason: "Live stream".into() }]);
    }

    #[test]
    fn a_new_tab_in_the_same_window_keeps_it() {


        let mut e = tabs_in_zen();
        // Onto a playing YouTube tab: the app changes, the window doesn't.
        let out = e.set_focus(&Focus { window: 7, ..at("zen.exe", "A song - YouTube - Zen Browser", Some(Context::Video)) });
        assert!(!out.contains(&Effect::AdjustClosed), "{out:?}");
        assert_eq!(runs(&e.on_input(C::KnobRight, true, 100)), vec![keys("ctrl+pagedown")]);
        let out = e.set_focus(&Focus { window: 7, ..at("zen.exe", "Notes - Zen Browser", None) });
        assert!(!out.contains(&Effect::AdjustClosed), "{out:?}");
        assert_eq!(runs(&e.on_input(C::KnobLeft, true, 200)), vec![keys("ctrl+pageup")]);
    }

    #[test]
    fn another_window_or_a_key_ends_it() {
        let mut e = tabs_in_zen();
        // Another Zen window: same app, still ends it.
        assert_eq!(e.set_focus(&Focus { window: 8, ..at("zen.exe", "Notes - Zen Browser", None) }), vec![Effect::AdjustClosed]);
        let mut e = tabs_in_zen();
        assert!(e.set_focus(&Focus { window: 9, ..at("Code.exe", "main.rs - Visual Studio Code", None) }).contains(&Effect::AdjustClosed));
        let mut e = tabs_in_zen();
        assert!(e.on_input(C::KnobPress, true, 100).contains(&Effect::AdjustClosed));
        let mut e = tabs_in_zen();
        assert!(e.on_input(C::SideRightLower, true, 100).contains(&Effect::AdjustClosed));
    }

    #[test]
    fn a_spin_moves_one_tab_a_notch() {
        let mut e = tabs_in_zen();
        let mut sent = 0;
        for n in 0..12 {
            sent += runs(&e.on_input(C::KnobRight, true, 1000 + n * 15)).len();
        }
        assert_eq!(sent, 12);
    }

    #[test]
    fn a_playing_web_page_keeps_its_page_controls() {
        let mut e = engine();
        e.set_focus(&at("zen.exe", "Some film - Hotstar", Some(Context::Video)));
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
        let labels: Vec<&str> = view.items.iter().map(|i| i.label.as_str()).collect();
        // The site's video items down the right, the browser's back up the
        // left, Tabs one notch left; the rest behind More.
        assert_eq!(labels, ["View", "Mute", "Back 10 s", "Forward 10 s", "More", "Previous", "Next", "Page back", "Tabs"]);
        e.on_input(C::SideRightLower, true, 100);
        // YouTube has them on its own wheel, once each.
        e.set_focus(&at("zen.exe", "A video - YouTube", Some(Context::Video)));
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 1000)[0] else { panic!() };
        let labels: Vec<&str> = view.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Captions", "View", "Next video", "Page back", "More", "Back 10 s", "Forward 10 s", "Speed", "Tabs"]);
        // A desktop player has none.
        e.on_input(C::SideRightLower, true, 1100);
        e.set_focus(&at("vlc.exe", "film", None));
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 2000)[0] else { panic!() };
        assert!(!view.items.iter().any(|i| i.label == "Refresh"));
    }

    #[test]
    fn lists_open_with_what_the_daemon_found() {
        let mut e = engine();
        e.on_input(C::SideLeftLower, true, 0);
        e.on_input(C::KnobRight, true, 100);
        e.on_input(C::KnobRight, true, 300);
        let fx = e.on_input(C::SideLeftLower, false, 500);
        assert_eq!(fx[1], Effect::ListWanted { name: "apps".into(), title: "Apps".into() });
        let entry = |label: &str, target: Target| ListEntry { label: label.into(), detail: String::new(), icon: "apps".into(), art: Some(format!("C:\\{label}.exe")), active: false, target };
        let fx = e.open_list("Apps", vec![entry("Venuta", Target::Action(Action::Launch("E:\\Apps\\Venuta\\app.exe".into()))), entry("Zen volume", Target::Turn(Action::None, Action::None))], 600);
        let Effect::Wheel(view) = &fx[0] else { panic!("{fx:?}") };
        assert!(view.rotating && view.index.is_none());
        assert_eq!(view.items[0].art.as_deref(), Some("C:\\Venuta.exe"));
        e.on_input(C::KnobRight, true, 700);
        assert_eq!(runs(&e.on_input(C::KnobPress, true, 900)), vec![Action::Launch("E:\\Apps\\Venuta\\app.exe".into())]);
        // Nothing found: nothing opens.
        assert!(e.open_list("Games", vec![], 1000).is_empty());
    }

    #[test]
    fn the_switcher_holds_alt_until_a_click_a_key_or_a_pause() {
        let mut e = engine();
        e.on_input(C::SideLeftLower, true, 0);
        e.on_input(C::KnobRight, true, 100);
        let fx = e.on_input(C::SideLeftLower, false, 300);
        assert_eq!(runs(&fx), vec![Action::Switch(SwitchOp::Open)]);
        assert_eq!(runs(&e.on_input(C::KnobRight, true, 500)), vec![Action::Switch(SwitchOp::Next)]);
        assert_eq!(runs(&e.on_input(C::KnobLeft, true, 700)), vec![Action::Switch(SwitchOp::Previous)]);
        assert_eq!(runs(&e.on_input(C::KnobPress, true, 900)), vec![Action::Switch(SwitchOp::Pick)]);
        // A key cancels; waiting picks.
        e.on_input(C::SideLeftLower, true, 1000);
        e.on_input(C::KnobRight, true, 1100);
        e.on_input(C::SideLeftLower, false, 1300);
        assert_eq!(runs(&e.on_input(C::TopRight, true, 1500)), vec![Action::Switch(SwitchOp::Cancel)]);
        e.on_input(C::SideLeftLower, true, 2000);
        e.on_input(C::KnobRight, true, 2100);
        e.on_input(C::SideLeftLower, false, 2300);
        assert_eq!(e.next_deadline(), Some(2300 + 5000));
        assert_eq!(runs(&e.tick(7300)), vec![Action::Switch(SwitchOp::Pick)]);
    }

    #[test]
    fn going_quiet_lets_go_of_alt_once_and_opens_nothing_after_it() {
        let mut e = engine();
        assert_eq!(e.quiet(), vec![]);
        e.on_input(C::SideLeftLower, true, 0);
        e.on_input(C::KnobRight, true, 100);
        e.on_input(C::SideLeftLower, false, 300);
        assert!(e.switching());
        assert_eq!(runs(&e.quiet()), vec![Action::Switch(SwitchOp::Cancel)]);
        assert!(!e.switching());
        assert_eq!(e.quiet(), vec![]);
        assert_eq!(e.next_deadline(), None);
        assert_eq!(e.tick(10_000), vec![]);
    }

    /// Up to Restart's confirm on the Power wheel.
    fn restart_asks(e: &mut Engine) {
        e.on_input(C::SideLeftLower, true, 0);
        // Power is four notches left, the farthest from a slip.
        for t in [100, 120, 140, 160] {
            e.on_input(C::KnobLeft, true, t);
        }
        e.on_input(C::SideLeftLower, false, 200);
        for t in [300, 600, 900, 1200] {
            e.on_input(C::KnobRight, true, t);
        }
        let fx = e.on_input(C::KnobPress, true, 1500);
        assert!(matches!(fx[1], Effect::Confirm { .. }), "{fx:?}");
    }

    #[test]
    fn a_click_after_going_quiet_cant_set_off_a_confirm() {
        let mut e = engine();
        restart_asks(&mut e);
        assert_eq!(e.quiet(), vec![Effect::ConfirmClosed]);
        assert!(!runs(&e.on_input(C::KnobPress, true, 1600)).iter().any(|a| matches!(a, Action::System(_))));
    }

    #[test]
    fn going_quiet_closes_a_wheel_nobody_can_see() {
        let mut e = engine();
        e.on_input(C::SideLeftLower, true, 0);
        e.on_input(C::SideLeftLower, false, 100);
        assert!(e.wheel_open());
        assert_eq!(e.quiet(), vec![Effect::WheelClosed]);
        assert!(!e.wheel_open());
        // The knob is back to what it does with nothing open.
        assert!(matches!(e.on_input(C::KnobRight, true, 2000)[0], Effect::Turned { kind: TurnKind::Volume, .. }));
    }

    #[test]
    fn going_quiet_closes_an_adjuster_too() {
        let mut e = engine();
        e.set_focus(&at("zen.exe", "docs", None));
        e.on_input(C::SideRightLower, true, 0);
        for t in [100, 400, 700] {
            e.on_input(C::KnobLeft, true, t);
        }
        e.on_input(C::SideRightLower, false, 1500);
        assert_eq!(e.quiet(), vec![Effect::AdjustClosed]);
        assert!(matches!(e.on_input(C::KnobRight, true, 3000)[0], Effect::Turned { kind: TurnKind::Volume, .. }));
    }

    #[test]
    fn memory_put_in_later_closes_typing_and_isnt_saved_over() {
        let mut e = engine();
        let mut out = Vec::new();
        e.start_typing(None, 0, &mut out);
        assert_eq!(e.set_typing_memory(Memory::default()), vec![Effect::WheelClosed]);
        assert!(!e.typing_open());
        assert!(e.take_typing_memory().is_none());
        assert_eq!(e.set_typing_memory(Memory::default()), vec![]);
    }

    #[test]
    fn going_quiet_ends_typing_and_keeps_what_it_learned() {
        let mut e = engine();
        let mut out = Vec::new();
        e.start_typing(None, 0, &mut out);
        assert!(e.typing_open());
        assert_eq!(e.quiet(), vec![Effect::WheelClosed]);
        assert!(!e.typing_open());
        assert_eq!(e.next_deadline(), None);
    }

    #[test]
    fn released_without_turning_after_a_hold_does_nothing() {
        let mut e = engine();
        e.on_input(C::SideLeftLower, true, 0);
        assert_eq!(e.on_input(C::SideLeftLower, false, 800), vec![Effect::WheelClosed]);
    }

    #[test]
    fn risky_items_need_a_second_click() {
        let mut e = engine();
        e.on_input(C::SideLeftLower, true, 0);
        for t in [100, 120, 140, 160] {
            e.on_input(C::KnobLeft, true, t);
        }
        let fx = e.on_input(C::SideLeftLower, false, 200);
        assert!(matches!(&fx[1], Effect::Wheel(v) if v.title == "Power"));
        for t in [300, 600, 900, 1200] {
            e.on_input(C::KnobRight, true, t);
        }
        // Restart asks first.
        let fx = e.on_input(C::KnobPress, true, 1500);
        assert_eq!(fx[1], Effect::Confirm { label: "Restart".into(), icon: "restart".into(), ms: CONFIRM_MS });
        assert!(runs(&fx).is_empty());
        // Turning cancels; clicking confirms.
        assert_eq!(e.on_input(C::KnobRight, true, 1600), vec![Effect::ConfirmClosed]);
    }

    #[test]
    fn adjusters_turn_the_knob_into_that_control() {
        let mut e = engine();
        e.set_focus(&at("zen.exe", "docs", None));
        e.on_input(C::SideRightLower, true, 0);
        for t in [100, 400, 700] {
            e.on_input(C::KnobLeft, true, t);
        }
        let fx = e.on_input(C::SideRightLower, false, 1500);
        assert!(matches!(&fx[1], Effect::Adjusting { label, icon, .. } if label == "Zoom" && icon == "zoom"));
        assert_eq!(runs(&e.on_input(C::KnobRight, true, 2000)), vec![keys("ctrl+equals")]);
        // A click hands the knob back to volume.
        assert_eq!(e.on_input(C::KnobPress, true, 2500), vec![Effect::AdjustClosed]);
        assert!(matches!(e.on_input(C::KnobRight, true, 3000)[0], Effect::Turned { kind: TurnKind::Volume, .. }));
    }

    #[test]
    fn app_wheels_leave_out_unset_slots_and_mark_missing_ones() {
        let mut e = engine();
        e.set_focus(&at("notepad.exe", "x", None));
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
        assert_eq!(view.items.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), ["Save", "Find", "Copy", "Paste", "Undo", "Redo", "Full screen", "Zoom"]);
        e.on_input(C::SideRightLower, false, 900);
        e.set_focus(&at("Code.exe", "x", None));
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 1000)[0] else { panic!() };
        assert_eq!(view.title, "VS Code · Work");
        assert_eq!(view.items.len(), 8);
        e.on_input(C::SideRightLower, false, 1900);
        e.set_focus(&at("mpc-hc64.exe", "film", None));
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 2000)[0] else { panic!() };
        // MPC has some of the video wheel's own keys: what any player can do
        // fills the wheel, nothing greyed shows, and Speed is one notch left.
        let labels: Vec<&str> = view.items.iter().map(|i| i.label.as_str()).collect();
        // Its only view, Full screen, takes the View slot itself.
        assert_eq!(labels, ["Subtitles on / off", "Full screen", "Next audio track", "Mute", "More", "Back 10 s", "Forward 10 s", "Previous", "Speed"]);
        assert!(view.items.iter().all(|i| i.enabled));
        // A `none` you put on a wheel yourself stays, greyed, where you put it.
        let mut config = Config::defaults();
        let none = Item { target: Target::Action(Action::None), label: Some("Spare".into()), icon: None, feel: None, confirm: false, view: None, off: None, only: false, why: None };
        let zoom = Item { target: Target::Intent("zoom".into()), label: None, icon: None, feel: None, confirm: false, view: None, off: None, only: false, why: None };
        config.contexts.get_mut(&Context::Work).unwrap().wheel = vec![none, zoom];
        let mut e = Engine::new(config);
        let Effect::Wheel(view) = &e.on_input(C::SideRightLower, true, 0)[0] else { panic!() };
        assert_eq!(view.items.iter().map(|i| (i.label.as_str(), i.enabled)).collect::<Vec<_>>(), [("Spare", false), ("Zoom", true)]);
    }


    #[test]
    fn another_key_closes_a_wheel_and_still_acts() {
        let mut e = engine();
        e.on_input(C::SideLeftLower, true, 0);
        e.on_input(C::SideLeftLower, false, 100);
        let fx = e.on_input(C::TopRight, true, 300);
        assert_eq!(fx[0], Effect::WheelClosed);
        assert_eq!(runs(&fx), vec![keys("ctrl+tab")]);
        // The wheel's own key closes it without acting.
        e.on_input(C::SideLeftLower, true, 1000);
        e.on_input(C::SideLeftLower, false, 1100);
        assert_eq!(e.on_input(C::SideLeftLower, true, 1500), vec![Effect::WheelClosed]);
    }

    #[test]
    fn holding_a_wheel_key_without_turning_hands_back() {
        let mut e = engine();
        e.on_input(C::SideLeftLower, true, 0);
        assert_eq!(e.next_deadline(), Some(10_000));
        assert_eq!(e.tick(10_000), vec![Effect::WheelClosed, Effect::HandBack]);
    }

    #[test]
    fn missing_intents_say_so_instead_of_doing_nothing() {
        let mut e = engine();
        e.set_focus(&at("zen.exe", "Song - JioSaavn", Some(Context::Music)));
        assert_eq!(e.on_input(C::TopMiddle, true, 0), vec![Effect::Unavailable { label: "Like".into() }]);
        e.set_focus(&at("Spotify.exe", "Spotify", None));
        assert_eq!(runs(&e.on_input(C::TopMiddle, true, 100)), vec![keys("alt+shift+b")]);
    }

    /// Volume steps for notches at these times (ms), all turning right.
    fn volume_steps(e: &mut Engine, times: &[u64]) -> Vec<i8> {
        times
            .iter()
            .flat_map(|&t| runs(&e.on_input(C::KnobRight, true, t)))
            .map(|a| match a {
                Action::Volume { delta, .. } => delta,
                other => panic!("not volume: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn an_ordinary_turn_moves_evenly() {
        // Notches 40 to 80 ms apart, as a normal turn comes (mixed, as
        // measured): every one is the same 2%.
        let mut e = engine();
        let times = [0, 60, 100, 150, 220, 260, 330, 380, 430];
        assert_eq!(volume_steps(&mut e, &times), vec![2; 9]);
    }

    #[test]
    fn a_spin_speeds_up_smoothly_and_stops_at_six() {
        let mut e = engine();
        let times: Vec<u64> = (0..16).map(|i| i * 18).collect();
        let steps = volume_steps(&mut e, &times);
        assert_eq!(steps[0], 2);
        assert!(steps.windows(2).all(|w| w[1] - w[0] <= 1), "no jumps: {steps:?}");
        assert_eq!(*steps.last().unwrap(), 6);
        assert!(steps.iter().all(|&s| s <= 6));
        // Bluetooth pairs (a few ms apart) inside an ordinary turn don't jump.
        let mut e = engine();
        let paired = [0, 70, 76, 150, 156, 230, 236];
        assert!(volume_steps(&mut e, &paired).iter().all(|&s| s <= 3));
    }

    #[test]
    fn a_pause_or_a_turn_back_starts_again_at_one_step() {
        let mut e = engine();
        let times: Vec<u64> = (0..10).map(|i| i * 18).collect();
        volume_steps(&mut e, &times);
        assert_eq!(volume_steps(&mut e, &[400]), vec![2]);
        let times: Vec<u64> = (0..10).map(|i| 1000 + i * 18).collect();
        volume_steps(&mut e, &times);
        assert_eq!(runs(&e.on_input(C::KnobLeft, true, 1190)), vec![Action::Volume { target: AudioTarget::Playing, delta: -2 }]);
    }

    #[test]
    fn own_volume_apps_are_found_by_media_id() {
        // Venuta follows Windows volume like every other app.
        let e = engine();
        assert!(e.own_volume("E:\\Apps\\Venuta\\app.exe").is_none());
        // An app can still ask for its own volume keys.
        let mine = Engine::new(Config::parse("[[app]]\nname = \"Player\"\nmatch = { exe = \"player.exe\" }\nown_volume = { left = \"keys:f1\", right = \"keys:f2\" }").unwrap());
        assert_eq!(mine.own_volume("C:\\player.exe").unwrap(), (keys("f1"), keys("f2")));
    }

    #[test]
    fn describe_lists_every_control() {
        let e = engine();
        let video = e.describe(Context::Video);
        assert_eq!(video.len(), 10);
        let main = &video.iter().find(|(k, _)| k == "top_middle").unwrap().1;
        assert_eq!((main.label.as_str(), main.icon.as_str()), ("Full screen", "fullscreen"));
    }
}
