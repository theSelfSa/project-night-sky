//! Wallpaper Engine under a change, as pure rules (from measured facts): what
//! each screen shows, what a change does with Wallpaper Engine and when, and
//! when the cover may let go of a Wallpaper Engine item.
//!
//! - **Seeing what plays.** `config.json` names the item on each `MonitorN`;
//!   Project Night Sky's own calls of the last moments count too, since Wallpaper
//!   Engine writes the file up to 0.8 s late.
//! - **Into an item** (from a picture or another item) the transition plays
//!   at once, into the item's own full-size still; Wallpaper Engine opens the
//!   item under it, and the paper fades from the still to the item once it
//!   draws. A quick run of changes opens only the one it rests on. Windows
//!   gets the still too, for the lock screen and Task View.
//! - **An item with only a small preview** (it hasn't posed yet) is never
//!   shown as that: the paper holds the old picture while Wallpaper Engine
//!   opens it underneath, and the transition reveals it once it draws.
//! - **Out of an item** the paper plays from the item's last frame, held,
//!   to the new picture, and Wallpaper Engine is closed under the new still.
//! - **Its first frame.** No single signal marks it; per kind:
//!   a scene in the same window: `config.json` + 100 ms; web: the
//!   `Intermediate D3D Window` shown + 150 ms; video: `WPEVideoWallpaper`
//!   shown + 700 ms; a scene in a new window: nothing, so the cap; 2 s after
//!   the call whatever happens. A close lets go once its window is gone.

/// The kind of a Wallpaper Engine item (`project.json`'s `type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Scene,
    Web,
    Video,
    /// An application or anything else: no signal is known.
    Other,
}

impl ItemKind {
    pub fn of(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "scene" | "preset" => Self::Scene,
            "web" => Self::Web,
            "video" => Self::Video,
            _ => Self::Other,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Scene => "scene",
            Self::Web => "web",
            Self::Video => "video",
            Self::Other => "other",
        }
    }
}

/// What one screen shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    /// Windows' own picture.
    Still,
    /// A Wallpaper Engine item (by its id), drawing over Windows' picture.
    Engine { id: String, kind: ItemKind },
}

impl Shown {
    pub fn live(&self) -> bool {
        matches!(self, Self::Engine { .. })
    }
}

/// One screen as Wallpaper Engine sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenFacts {
    /// The shell's monitor id.
    pub monitor: String,
    /// Wallpaper Engine's `MonitorN` for it, when it has one.
    pub location: Option<String>,
    pub shown: Shown,
}

/// Wallpaper Engine now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub installed: bool,
    pub running: bool,
    pub screens: Vec<ScreenFacts>,
}

impl Facts {
    /// What `monitor` shows (a still when Wallpaper Engine isn't running).
    pub fn shown_on(&self, monitor: &str) -> Shown {
        if !self.running {
            return Shown::Still;
        }
        self.screen(monitor).map_or(Shown::Still, |s| s.shown.clone())
    }

    pub fn screen(&self, monitor: &str) -> Option<&ScreenFacts> {
        self.screens.iter().find(|s| nightsky_win::wallpaper::same_screen(&s.monitor, monitor))
    }

    /// The facts with Project Night Sky's own calls laid over: Wallpaper Engine writes
    /// `config.json` late, so a call counts for more than the file until the
    /// file has caught up with it ([`Asked::counts`]).
    pub fn with_asked(mut self, asked: &[Asked], now: f64) -> Self {
        for a in asked {
            if let Some(s) = self.screens.iter_mut().find(|s| nightsky_win::wallpaper::same_screen(&s.monitor, &a.monitor))
                && a.counts(&s.shown, now)
            {
                s.shown = a.shown.clone();
            }
        }
        self
    }

    /// From the sources thread's answer (`Ask::EngineFacts`).
    pub fn from_json(v: &serde_json::Value) -> Self {
        let screens = v["screens"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| {
                let monitor = s["screen"].as_str()?.to_string();
                let location = s["location"].as_str().map(str::to_string);
                let shown = match s["item"].as_str().filter(|i| !i.is_empty()) {
                    Some(id) => Shown::Engine { id: id.to_string(), kind: ItemKind::of(s["kind"].as_str().unwrap_or_default()) },
                    None => Shown::Still,
                };
                Some(ScreenFacts { monitor, location, shown })
            })
            .collect();
        Self { installed: v["installed"].as_bool().unwrap_or(false), running: v["running"].as_bool().unwrap_or(false), screens }
    }
}

/// How long any call of Project Night Sky's counts over `config.json` (it was seen
/// written up to 0.8 s after the call, and once, for a video, not within 3 s).
pub const ASKED_FRESH: f64 = 3.0;

/// A call Project Night Sky made: `monitor` shows this now. One a screen, the last.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub monitor: String,
    pub shown: Shown,
    pub at: f64,
    /// What `config.json` named there when the call went out.
    pub was: Shown,
    /// `config.json` has named something else there since.
    pub caught_up: bool,
}

impl Asked {
    /// Whether the call counts over `named`, what `config.json` names there:
    /// for a moment always, and an item opened until the file names anything
    /// but what it did at the call. (Forgotten sooner, a picture set next
    /// left the video playing under the paper, as nothing said to close it.
    /// Believed too long, all it costs is a close with nothing to close; a
    /// close believed too long would leave a wallpaper playing, so that one
    /// is only for the moment.)
    pub fn counts(&self, named: &Shown, now: f64) -> bool {
        now - self.at <= ASKED_FRESH || (self.shown.live() && !self.caught_up && *named == self.was)
    }
}

/// Keeps `calls` as the last made on their screens, over `asked`.
pub fn called(asked: &mut Vec<Asked>, named: &Facts, calls: Vec<(String, Shown)>, now: f64) {
    for (monitor, shown) in calls {
        asked.retain(|a| !nightsky_win::wallpaper::same_screen(&a.monitor, &monitor));
        let was = named.shown_on(&monitor);
        asked.push(Asked { monitor, shown, at: now, was, caught_up: false });
    }
}

/// `config.json` read again: the calls it has caught up with are marked, and
/// those that no longer count go.
pub fn read_again(asked: &mut Vec<Asked>, named: &Facts, now: f64) {
    for a in asked.iter_mut() {
        a.caught_up |= named.shown_on(&a.monitor) != a.was;
    }
    asked.retain(|a| a.counts(&named.shown_on(&a.monitor), now));
}

/// How long after its window is there a Wallpaper Engine just started has
/// surely drawn in it (a video takes the longest).
pub const STARTED_DRAWS: f64 = 3.0;
/// And how long it's waited for with no window seen.
pub const STARTED_CAP: f64 = 10.0;

/// Wallpaper Engine started while the paper showed a still, as it does at
/// sign-in when Project Night Sky is up first. The still stays until the live
/// wallpaper is drawn under it, so its black window is never seen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Started {
    since: f64,
    window: Option<f64>,
}

impl Started {
    pub fn new(now: f64) -> Self {
        Self { since: now, window: None }
    }

    /// Whether the still may go, `window` being whether Wallpaper Engine has
    /// one on every screen it plays on.
    pub fn drawn(&mut self, window: bool, now: f64) -> bool {
        self.window = if window { self.window.or(Some(now)) } else { None };
        self.window.is_some_and(|at| now - at >= STARTED_DRAWS) || now - self.since >= STARTED_CAP
    }
}

/// A Wallpaper Engine item a change goes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub id: String,
    pub kind: ItemKind,
    /// The still of it Project Night Sky draws and gives Windows.
    pub still: String,
    /// Its `schemecolor` (none when it is 0 0 0).
    pub scheme: Option<u32>,
    /// The still is full size, not its small preview.
    pub sharp: bool,
}

/// When a change calls Wallpaper Engine (to open or to close, as the plan's
/// screens say).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Before the transition, under the paper holding the old picture: the
    /// transition waits for the item's first frame (into an item).
    First,
    /// Once the transition has ended on the item's own still, which the paper
    /// keeps until the item draws under it (into an item).
    After,
    /// Once the transition has landed on the new still (out of an item).
    AtEnd,
}

/// How long the cover may wait for Wallpaper Engine's first frame after the
/// call (the slowest seen: 1.65 s).
pub const CAP: f64 = 2.0;
/// How long it may wait for a closed item's window to go (seen: 95 ms).
pub const CLOSE_CAP: f64 = 0.6;
/// A scene in the same window: after `config.json` names it.
pub const SAME_WINDOW_AFTER: f64 = 0.10;
/// Web: after its `Intermediate D3D Window` shows.
pub const WEB_AFTER: f64 = 0.15;
/// Video: after its `WPEVideoWallpaper` window shows.
pub const VIDEO_AFTER: f64 = 0.70;

/// When the cover may let go of one screen's new item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// The old item was a scene drawing there: its window is used again.
    SameWindow,
    Web,
    Video,
    /// A scene in a new window, or anything unknown: only the cap.
    NewWindow,
}

impl Rule {
    pub fn of(from: &Shown, to: ItemKind) -> Self {
        match (from, to) {
            (Shown::Engine { kind: ItemKind::Scene, .. }, ItemKind::Scene) => Self::SameWindow,
            (_, ItemKind::Web) => Self::Web,
            (_, ItemKind::Video) => Self::Video,
            _ => Self::NewWindow,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::SameWindow => "same window",
            Self::Web => "web",
            Self::Video => "video",
            Self::NewWindow => "new window",
        }
    }

    /// The window class whose showing this rule waits for.
    pub fn window(self) -> Option<&'static str> {
        match self {
            Self::Web => Some(WEB_WINDOW),
            Self::Video => Some(VIDEO_WINDOW),
            Self::SameWindow | Self::NewWindow => None,
        }
    }
}

/// The web render window Wallpaper Engine's browser shows just before content.
pub const WEB_WINDOW: &str = "Intermediate D3D Window";
/// Wallpaper Engine's video window.
pub const VIDEO_WINDOW: &str = "WPEVideoWallpaper";

/// One screen of a change, as planned.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenPlan {
    pub monitor: String,
    /// The old picture is Wallpaper Engine playing: the paper holds its
    /// last frame as the old side.
    pub live_from: bool,
    /// Wallpaper Engine's place for it, for a call.
    pub location: Option<String>,
    /// For a change into an item: when it may let go.
    pub rule: Option<Rule>,
    /// For a change to a still: Wallpaper Engine is closed here.
    pub close: bool,
}

/// What a change does about Wallpaper Engine.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub screens: Vec<ScreenPlan>,
    pub step: Option<Step>,
    /// The new picture is a Wallpaper Engine item.
    pub target: Option<Target>,
}

impl Plan {
    /// Any screen's old picture is live.
    pub fn live_from(&self) -> bool {
        self.screens.iter().any(|s| s.live_from)
    }

    /// The screens Wallpaper Engine opens the item on: (monitor, location).
    pub fn opens(&self) -> Vec<(String, String)> {
        if self.target.is_none() {
            return Vec::new();
        }
        self.screens.iter().filter_map(|s| Some((s.monitor.clone(), s.location.clone()?))).collect()
    }

    /// The screens Wallpaper Engine closes on.
    pub fn closes(&self) -> Vec<(String, String)> {
        self.screens.iter().filter(|s| s.close).filter_map(|s| Some((s.monitor.clone(), s.location.clone()?))).collect()
    }
}

/// Why a change into an item can't be made (said before anything covers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    NotInstalled,
    NotRunning,
    /// A screen Wallpaper Engine has no place for yet.
    NoPlace(String),
}

impl Refused {
    pub fn why(&self) -> String {
        match self {
            Self::NotInstalled => "Wallpaper Engine isn't installed".into(),
            Self::NotRunning => "Wallpaper Engine isn't running".into(),
            Self::NoPlace(_) => "That screen isn't in Wallpaper Engine's list yet".into(),
        }
    }
}

/// What a change does about Wallpaper Engine on the screens it goes to.
/// Into an item: a refusal when Wallpaper Engine isn't there to take it
/// (nothing moves, no call goes out); else it opens once the transition has
/// ended on its still, or first when it has no full-size one. Out of one: it
/// closes at the end.
pub fn plan(facts: &Facts, monitors: &[String], target: Option<Target>) -> Result<Plan, Refused> {
    if target.is_some() {
        if !facts.installed {
            return Err(Refused::NotInstalled);
        }
        if !facts.running {
            return Err(Refused::NotRunning);
        }
    }
    let mut screens = Vec::new();
    for m in monitors {
        let shown = facts.shown_on(m);
        let location = facts.screen(m).and_then(|s| s.location.clone());
        let live = shown.live();
        let rule = match &target {
            Some(t) => {
                if location.is_none() {
                    return Err(Refused::NoPlace(m.clone()));
                }
                Some(Rule::of(&shown, t.kind))
            }
            None => None,
        };
        screens.push(ScreenPlan { monitor: m.clone(), live_from: live, location: location.filter(|_| live || target.is_some()), rule, close: live && target.is_none() });
    }
    let calls = target.is_some() || screens.iter().any(|s| s.close);
    let step = calls.then_some(match &target {
        Some(t) if t.sharp => Step::After,
        Some(_) => Step::First,
        None => Step::AtEnd,
    });
    Ok(Plan { screens, step, target })
}

/// Which signal let the cover go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// `config.json` and a window's showing.
    ConfigWindow,
    /// `config.json` alone (a scene in the same window).
    Config,
    /// Nothing came in time.
    Cap,
    /// The closed item's window went.
    Closed,
}

impl Signal {
    pub fn name(self) -> &'static str {
        match self {
            Self::ConfigWindow => "config+window",
            Self::Config => "config",
            Self::Cap => "cap",
            Self::Closed => "closed",
        }
    }
}

/// One screen waiting for its new item.
#[derive(Clone, Debug, PartialEq)]
struct Waiting {
    monitor: String,
    rule: Rule,
    /// When `config.json` named the item there.
    config: Option<f64>,
    /// When the rule's window showed there.
    window: Option<f64>,
}

impl Waiting {
    fn done(&self, now: f64) -> Option<Signal> {
        let config = self.config?;
        match self.rule {
            Rule::SameWindow => (now >= config + SAME_WINDOW_AFTER).then_some(Signal::Config),
            Rule::Web => self.window.filter(|w| now >= w + WEB_AFTER).map(|_| Signal::ConfigWindow),
            Rule::Video => self.window.filter(|w| now >= w + VIDEO_AFTER).map(|_| Signal::ConfigWindow),
            Rule::NewWindow => None,
        }
    }
}

/// A change waiting for Wallpaper Engine, from the call on.
#[derive(Clone, Debug, PartialEq)]
pub struct Hold {
    called: f64,
    opens: Vec<Waiting>,
    /// Closed screens whose windows are still there (monitor, gone at).
    closes: Vec<(String, Option<f64>)>,
    released: Option<Signal>,
}

impl Hold {
    /// From the call at `called`: the screens opening (monitor, rule) and
    /// those closing.
    pub fn new(called: f64, opens: &[(String, Rule)], closes: &[String]) -> Self {
        Self {
            called,
            opens: opens.iter().map(|(m, r)| Waiting { monitor: m.clone(), rule: *r, config: None, window: None }).collect(),
            closes: closes.iter().map(|m| (m.clone(), None)).collect(),
            released: None,
        }
    }

    /// `config.json` names the new item on `monitor`.
    pub fn config(&mut self, monitor: &str, at: f64) {
        for w in self.opens.iter_mut().filter(|w| nightsky_win::wallpaper::same_screen(&w.monitor, monitor)) {
            w.config.get_or_insert(at);
        }
    }

    /// A Wallpaper Engine window of `class` showed on `monitor`. Only a
    /// showing after the call counts.
    pub fn window(&mut self, monitor: &str, class: &str, at: f64) {
        if at < self.called {
            return;
        }
        for w in self.opens.iter_mut().filter(|w| nightsky_win::wallpaper::same_screen(&w.monitor, monitor) && w.rule.window() == Some(class)) {
            w.window.get_or_insert(at);
        }
    }

    /// The closed item's window on `monitor` is gone.
    pub fn gone(&mut self, monitor: &str, at: f64) {
        for c in self.closes.iter_mut().filter(|c| nightsky_win::wallpaper::same_screen(&c.0, monitor)) {
            c.1.get_or_insert(at);
        }
    }

    /// The screens still waiting for a window to go.
    pub fn closing(&self) -> Vec<String> {
        self.closes.iter().filter(|c| c.1.is_none()).map(|c| c.0.clone()).collect()
    }

    /// Which window classes are still waited for.
    pub fn wants_windows(&self) -> bool {
        self.opens.iter().any(|w| w.window.is_none() && w.rule.window().is_some()) || !self.closing().is_empty()
    }

    /// Whether `config.json` is still waited for.
    #[cfg(test)]
    pub fn wants_config(&self) -> bool {
        self.opens.iter().any(|w| w.config.is_none())
    }

    /// Whether the cover may go now, and why. `flushed` says the compositor
    /// has drawn twice since the last closed window went (Windows' picture
    /// is on screen then). Once it says so, it says the same after.
    pub fn release(&mut self, now: f64, flushed: bool) -> Option<Signal> {
        if self.released.is_some() {
            return self.released;
        }
        let opens: Option<Vec<Signal>> = self.opens.iter().map(|w| w.done(now)).collect();
        let closed = self.closes.iter().all(|c| c.1.is_some()) && (self.closes.is_empty() || flushed);
        let signal = match opens {
            Some(all) if closed => {
                if all.contains(&Signal::ConfigWindow) {
                    Some(Signal::ConfigWindow)
                } else if !all.is_empty() {
                    Some(Signal::Config)
                } else if !self.closes.is_empty() {
                    Some(Signal::Closed)
                } else {
                    None
                }
            }
            _ => None,
        };
        let cap = if self.opens.is_empty() { CLOSE_CAP } else { CAP };
        self.released = signal.or_else(|| (now >= self.called + cap).then_some(Signal::Cap));
        self.released
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "\\\\?\\DISPLAY#AAA#1";
    const B: &str = "\\\\?\\DISPLAY#BBB#2";

    fn scene(id: &str) -> Shown {
        Shown::Engine { id: id.into(), kind: ItemKind::Scene }
    }

    fn facts(running: bool, a: Shown, b: Shown) -> Facts {
        Facts {
            installed: true,
            running,
            screens: vec![
                ScreenFacts { monitor: A.into(), location: Some("Monitor0".into()), shown: a },
                ScreenFacts { monitor: B.into(), location: Some("Monitor1".into()), shown: b },
            ],
        }
    }

    fn target(kind: ItemKind) -> Target {
        Target { id: "42".into(), kind, still: "C:\\still.jpg".into(), scheme: None, sharp: false }
    }

    fn both() -> Vec<String> {
        vec![A.into(), B.into()]
    }

    #[test]
    fn a_still_goes_once_a_started_wallpaper_engine_has_drawn() {
        let mut s = Started::new(100.0);
        assert!(!s.drawn(false, 101.0), "no window yet");
        assert!(!s.drawn(true, 102.0) && !s.drawn(true, 104.9), "its window is there, black at first");
        assert!(s.drawn(true, 102.0 + STARTED_DRAWS));
        let mut s = Started::new(100.0);
        assert!(!s.drawn(true, 101.0) && !s.drawn(false, 103.0), "it took its window away again");
        assert!(!s.drawn(true, 104.5), "so the wait starts again");
        assert!(s.drawn(false, 100.0 + STARTED_CAP), "never longer than this, whatever it does");
    }

    #[test]
    fn kinds_are_read_from_project_types() {
        assert_eq!(ItemKind::of("Scene"), ItemKind::Scene);
        assert_eq!(ItemKind::of("web"), ItemKind::Web);
        assert_eq!(ItemKind::of(" video "), ItemKind::Video);
        assert_eq!(ItemKind::of("application"), ItemKind::Other);
        assert_eq!(ItemKind::of(""), ItemKind::Other);
    }

    #[test]
    fn the_rule_follows_the_window_wallpaper_engine_uses() {
        assert_eq!(Rule::of(&scene("1"), ItemKind::Scene), Rule::SameWindow);
        assert_eq!(Rule::of(&Shown::Still, ItemKind::Scene), Rule::NewWindow, "after a still (or a close) the window is new");
        assert_eq!(Rule::of(&Shown::Engine { id: "1".into(), kind: ItemKind::Web }, ItemKind::Scene), Rule::NewWindow);
        assert_eq!(Rule::of(&Shown::Engine { id: "1".into(), kind: ItemKind::Video }, ItemKind::Scene), Rule::NewWindow);
        assert_eq!(Rule::of(&scene("1"), ItemKind::Web), Rule::Web);
        assert_eq!(Rule::of(&Shown::Still, ItemKind::Video), Rule::Video);
        assert_eq!(Rule::of(&Shown::Still, ItemKind::Other), Rule::NewWindow);
    }

    #[test]
    fn still_to_item_opens_first_under_the_held_picture() {
        let p = plan(&facts(true, Shown::Still, Shown::Still), &both(), Some(target(ItemKind::Scene))).unwrap();
        assert_eq!(p.step, Some(Step::First));
        assert!(!p.live_from());
        assert_eq!(p.opens(), vec![(A.to_string(), "Monitor0".to_string()), (B.to_string(), "Monitor1".to_string())]);
        assert!(p.closes().is_empty());
        assert!(p.screens.iter().all(|s| s.rule == Some(Rule::NewWindow)));
    }

    #[test]
    fn item_to_still_plays_from_the_held_frame_and_closes_at_the_end() {
        let p = plan(&facts(true, scene("1"), Shown::Still), &both(), None).unwrap();
        assert_eq!(p.step, Some(Step::AtEnd));
        assert!(p.live_from());
        assert_eq!(p.closes(), vec![(A.to_string(), "Monitor0".to_string())], "only the screen it plays on");
        assert!(p.opens().is_empty());
        assert!(p.screens[0].live_from && !p.screens[1].live_from);
    }

    #[test]
    fn item_to_item_holds_the_old_frame_and_opens_first() {
        let p = plan(&facts(true, scene("1"), scene("2")), &both(), Some(target(ItemKind::Scene))).unwrap();
        assert_eq!(p.step, Some(Step::First));
        assert!(p.live_from());
        assert!(p.screens.iter().all(|s| s.rule == Some(Rule::SameWindow) && !s.close));
        let web = plan(&facts(true, scene("1"), Shown::Still), &both(), Some(target(ItemKind::Web))).unwrap();
        assert_eq!(web.step, Some(Step::First));
        assert_eq!(web.screens[0].rule, Some(Rule::Web));
    }

    #[test]
    fn an_item_with_a_full_size_still_opens_after_the_transition() {
        let sharp = |kind| Some(Target { sharp: true, ..target(kind) });
        for from in [Shown::Still, scene("1")] {
            let p = plan(&facts(true, from.clone(), Shown::Still), &both(), sharp(ItemKind::Scene)).unwrap();
            assert_eq!((p.step, p.live_from(), p.opens().len()), (Some(Step::After), from.live(), 2));
        }
    }

    #[test]
    fn still_to_still_does_nothing_with_wallpaper_engine() {
        let p = plan(&facts(true, Shown::Still, Shown::Still), &both(), None).unwrap();
        assert_eq!(p, Plan { screens: p.screens.clone(), step: None, target: None });
        assert!(!p.live_from());
        let off = plan(&facts(false, scene("1"), scene("2")), &both(), None).unwrap();
        assert_eq!(off.step, None, "not running: nothing of it shows, nothing to close");
        assert!(off.closes().is_empty());
    }

    #[test]
    fn only_the_screens_asked_for_are_touched() {
        let p = plan(&facts(true, scene("1"), scene("2")), &[B.to_string()], None).unwrap();
        assert_eq!(p.closes(), vec![(B.to_string(), "Monitor1".to_string())]);
        let p = plan(&facts(true, Shown::Still, Shown::Still), &[B.to_string()], Some(target(ItemKind::Video))).unwrap();
        assert_eq!(p.opens(), vec![(B.to_string(), "Monitor1".to_string())]);
    }

    #[test]
    fn an_item_is_refused_before_anything_covers_when_it_cant_be_shown() {
        let t = Some(target(ItemKind::Scene));
        assert_eq!(plan(&facts(false, Shown::Still, Shown::Still), &both(), t.clone()), Err(Refused::NotRunning));
        assert_eq!(plan(&Facts::default(), &both(), t.clone()), Err(Refused::NotInstalled));
        let mut f = facts(true, Shown::Still, Shown::Still);
        f.screens[1].location = None;
        assert_eq!(plan(&f, &both(), t), Err(Refused::NoPlace(B.to_string())));
        assert_eq!(Refused::NotRunning.why(), "Wallpaper Engine isn't running");
    }

    #[test]
    fn our_own_calls_count_over_a_late_config() {
        let f = facts(true, Shown::Still, Shown::Still);
        let mut asked = Vec::new();
        called(&mut asked, &f, vec![(A.into(), scene("9"))], 10.0);
        assert_eq!(f.clone().with_asked(&asked, 11.0).shown_on(A), scene("9"));
        assert_eq!(f.clone().with_asked(&asked, 11.0).shown_on(B), Shown::Still);
        // The file names another one: the user's own choice, after a moment.
        let other = facts(true, scene("4"), Shown::Still);
        assert_eq!(other.clone().with_asked(&asked, 10.0 + ASKED_FRESH + 0.1).shown_on(A), scene("4"));
        // A close counts for a moment only: the file naming an item then is
        // an item playing.
        called(&mut asked, &other, vec![(A.into(), Shown::Still)], 20.0);
        assert_eq!(asked.len(), 1, "the last call on a screen is the one kept");
        assert_eq!(other.clone().with_asked(&asked, 21.0).shown_on(A), Shown::Still);
        assert_eq!(other.with_asked(&asked, 20.0 + ASKED_FRESH + 0.1).shown_on(A), scene("4"));
    }

    /// The live bug: a picture set after opening a video, before config.json
    /// named it, left the video playing under the paper.
    #[test]
    fn a_picture_after_a_video_the_config_hasnt_named_still_closes_it() {
        let late = facts(true, Shown::Still, Shown::Still);
        let video = Shown::Engine { id: "7".into(), kind: ItemKind::Video };
        let mut asked = Vec::new();
        called(&mut asked, &late, vec![(A.into(), video.clone())], 10.0);
        for now in [10.5, 14.0, 60.0] {
            read_again(&mut asked, &late, now);
            let p = plan(&late.clone().with_asked(&asked, now), &[A.to_string()], None).unwrap();
            assert_eq!((p.closes(), p.step), (vec![(A.to_string(), "Monitor0".to_string())], Some(Step::AtEnd)), "at {now}");
        }
        // The file catches up, then the user closes it there: no more.
        read_again(&mut asked, &facts(true, video, Shown::Still), 61.0);
        assert!(asked.is_empty());
        called(&mut asked, &late, vec![(A.into(), scene("7"))], 70.0);
        read_again(&mut asked, &facts(true, scene("7"), Shown::Still), 70.5);
        read_again(&mut asked, &late, 74.0);
        assert_eq!(plan(&late.clone().with_asked(&asked, 74.0), &[A.to_string()], None).unwrap().step, None);
        // Closed by Project Night Sky since: the older open doesn't come back.
        called(&mut asked, &late, vec![(A.into(), scene("7"))], 80.0);
        called(&mut asked, &late, vec![(A.into(), Shown::Still)], 81.0);
        assert_eq!(late.with_asked(&asked, 99.0).shown_on(A), Shown::Still);
    }

    #[test]
    fn facts_are_read_from_the_sources_answer() {
        let v = serde_json::json!({ "installed": true, "running": true, "screens": [
            { "screen": A, "location": "Monitor0", "item": "123", "kind": "web" },
            { "screen": B, "location": null, "item": null },
        ]});
        let f = Facts::from_json(&v);
        assert!(f.installed && f.running);
        assert_eq!(f.shown_on(A), Shown::Engine { id: "123".into(), kind: ItemKind::Web });
        assert_eq!(f.screen(B).unwrap().location, None);
        assert_eq!(f.shown_on(B), Shown::Still);
        assert_eq!(Facts::from_json(&serde_json::Value::Null), Facts::default());
    }

    #[test]
    fn a_scene_in_the_same_window_goes_a_moment_after_config() {
        let mut h = Hold::new(1.0, &[(A.into(), Rule::SameWindow)], &[]);
        assert_eq!(h.release(1.3, false), None);
        h.config(A, 1.3);
        assert_eq!(h.release(1.35, false), None);
        assert_eq!(h.release(1.3 + SAME_WINDOW_AFTER, false), Some(Signal::Config));
        assert_eq!(h.release(9.0, false), Some(Signal::Config), "it stays said");
    }

    #[test]
    fn web_and_video_wait_for_config_and_their_window() {
        let mut h = Hold::new(0.0, &[(A.into(), Rule::Web)], &[]);
        h.window(A, WEB_WINDOW, 0.6);
        assert_eq!(h.release(0.9, false), None, "the window alone isn't enough");
        h.config(A, 0.95);
        assert_eq!(h.release(0.95, false), Some(Signal::ConfigWindow));
        let mut v = Hold::new(0.0, &[(A.into(), Rule::Video)], &[]);
        v.config(A, 0.5);
        v.window(A, WEB_WINDOW, 0.3);
        assert_eq!(v.release(1.5, false), None, "another class doesn't count");
        v.window(A, VIDEO_WINDOW, 0.4);
        assert_eq!(v.release(0.4 + VIDEO_AFTER - 0.01, false), None);
        assert_eq!(v.release(0.4 + VIDEO_AFTER, false), Some(Signal::ConfigWindow));
        let mut early = Hold::new(5.0, &[(A.into(), Rule::Video)], &[]);
        early.window(A, VIDEO_WINDOW, 4.9);
        assert!(early.wants_windows(), "a window from before the call is the old one");
    }

    #[test]
    fn a_new_window_scene_waits_for_the_cap() {
        let mut h = Hold::new(2.0, &[(A.into(), Rule::NewWindow)], &[]);
        h.config(A, 2.1);
        assert_eq!(h.release(2.0 + CAP - 0.01, false), None);
        assert_eq!(h.release(2.0 + CAP, false), Some(Signal::Cap));
    }

    #[test]
    fn every_screen_must_be_ready() {
        let mut h = Hold::new(0.0, &[(A.into(), Rule::SameWindow), (B.into(), Rule::Web)], &[]);
        h.config(A, 0.2);
        h.config(B, 0.2);
        assert_eq!(h.release(0.5, false), None, "B's window hasn't shown");
        h.window(B, WEB_WINDOW, 0.6);
        assert_eq!(h.release(0.8, false), Some(Signal::ConfigWindow));
    }

    #[test]
    fn a_close_goes_once_its_window_is_gone_and_drawn_over() {
        let mut h = Hold::new(0.0, &[], &[A.into()]);
        assert!(h.wants_windows() && !h.wants_config());
        assert_eq!(h.closing(), vec![A.to_string()]);
        assert_eq!(h.release(0.05, true), None);
        h.gone(A, 0.09);
        assert_eq!(h.release(0.1, false), None, "Windows' picture isn't drawn yet");
        assert_eq!(h.release(0.12, true), Some(Signal::Closed));
        let mut slow = Hold::new(0.0, &[], &[A.into()]);
        assert_eq!(slow.release(CLOSE_CAP, false), Some(Signal::Cap));
    }

    #[test]
    fn signals_are_named_for_status() {
        let names: Vec<&str> = [Signal::ConfigWindow, Signal::Config, Signal::Cap, Signal::Closed].iter().map(|s| s.name()).collect();
        assert_eq!(names, ["config+window", "config", "cap", "closed"]);
    }
}
