//! One wallpaper change on the paper, as a pure state machine on a clock it
//! is given (seconds), so every path is tested without a screen or a shell:
//!
//! Idle → Decoding → (Holding) → Priming → Animating → (Waking → Revealing) → Idle.
//!
//! The paper (Project Night Sky's own windows on the desktop layer) shows every still
//! and plays every transition, as skwd-paper does; nothing hands over to
//! Windows mid-change and nothing waits for it.
//!
//! - **Decoding.** The new picture is decoded and put on the graphics card
//!   (and a live old side held) before anything moves. The paper keeps
//!   showing the old picture meanwhile. A file that won't open never moves
//!   anything and is never set.
//! - **Holding.** Into a Wallpaper Engine item with no full-size still: it is opened under the
//!   paper, which keeps holding the old picture until the item's first frame
//!   is up (or a cap).
//! - **Priming.** Progress 0 is presented on every screen; the clock starts
//!   only once every screen has shown it, so setup is never part of the
//!   duration.
//! - **Animating.** Linear progress over the duration; then the paper keeps
//!   the new still. Windows is told in the background as the transition
//!   starts (a quick run of changes tells it only where the run rests), only
//!   so the lock screen, Task View and a Project Night Sky exit show the right picture.
//! - **Into an item with a full-size still** the transition plays towards
//!   that still, and the item is opened under the paper as it starts. Once it
//!   draws, the new side turns from the still into the item itself
//!   ([`Machine::live_share`]), so by the end it moves already.
//! - **Waking, Revealing.** An item that takes longer than the transition:
//!   the paper keeps the still until it draws (or a cap), then fades to it.

/// Who asked: the open picker or something outside it. Both play on the
/// paper now; it is kept for what callers say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taker {
    Desktop,
    Picker,
}

/// One change asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// Newer requests have larger ids.
    pub id: u64,
    /// The picture Windows is given (an item's still, a baked copy).
    pub path: String,
    /// Seconds; 0 changes at once.
    pub duration: f64,
    pub taker: Taker,
    /// Don't tell Windows until this long after asking (a quick run of
    /// "next" sets only where it rests).
    pub set_delay: f64,
    /// When Wallpaper Engine is called, if it is.
    pub engine: Option<super::live::Step>,
    /// How long the old picture is held for its first frame (seconds).
    pub first_frame: f64,
    /// The transition can show the item itself on its new side as it plays.
    pub blends: bool,
    /// The item is opened as the transition plays, not after it.
    pub early: bool,
}

impl Request {
    pub fn instant(&self) -> bool {
        self.duration <= 0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Decoding,
    Holding,
    Priming,
    Animating,
    Waking,
    Revealing,
}

/// What happened.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Want(Request),
    /// The new picture is on the card (and any live old side held).
    Decoded(u64),
    DecodeFailed(u64, String),
    /// Every screen has shown progress 0 of change `id`.
    Primed(u64),
    /// `SetWallpaper` came back.
    Set { id: u64, ok: bool },
    /// Wallpaper Engine's first frame for change `id` is up (or the wait
    /// ran out).
    LiveReleased(u64),
    /// Sleep, lock or a screen change: finish now.
    Abrupt,
    Tick,
}

/// What to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Decode this request's picture (and hold a live old side).
    Decode(Request),
    /// Present progress 0 of this change on every screen, then say `Primed`.
    Prime(u64),
    /// The transition has ended on the item's still: the paper keeps it,
    /// ready to fade to what Wallpaper Engine draws under it.
    Wake(u64),
    /// The paper's frame as it is becomes the old side of what comes next.
    Freeze,
    /// A change was given up while its frame was frozen: the paper shows
    /// the last still it landed on (or was going to).
    Unfreeze,
    /// Tell Windows, in the background.
    Set(Request),
    /// Call Wallpaper Engine for this change (open or close, as planned).
    Engine(u64),
    /// The transition is over: the paper keeps change `id`'s new still.
    Land(u64),
    Failed(u64, String),
    Finished(u64),
}

/// How long a decode may take.
pub const DECODE_LIMIT: f64 = 5.0;
/// How long progress 0 may take to show on every screen before the clock
/// starts anyway (a hidden window never says it was shown).
pub const PRIME_CAP: f64 = 0.25;
/// The longest the paper holds the old picture for Wallpaper Engine's first
/// frame, whatever the wall says (1.5 s, then reveal anyway).
pub const LIVE_LIMIT: f64 = 1.5;
/// The same for a video item: they drew 1.3 s after the call and later in
/// live runs, too near 1.5 s.
pub const VIDEO_LIMIT: f64 = 3.0;
/// An item says it draws a moment before it does: its still stays this much longer.
pub const WAKE_MARGIN: f64 = 0.25;
/// How long the fade from an item's still to the item takes.
pub const REVEAL: f64 = 0.28;

#[derive(Clone, Debug)]
pub struct Machine {
    stage: Stage,
    now: f64,
    cur: Option<Request>,
    asked: f64,
    since: f64,
    anim_start: f64,
    /// The paper shows a frozen frame (a change cut short): a failure must
    /// put a still back.
    frozen: bool,
    /// Windows' set still to come for the last change (its delay not out).
    pending_set: Option<(Request, f64)>,
    /// The request Windows was last given.
    set_id: Option<u64>,
    /// Wallpaper Engine called for this change, and when.
    called: Option<(u64, f64)>,
    /// Waking: when the still goes.
    reveal_at: f64,
    /// Animating: when the item, drawing already, comes in for its still.
    live_at: Option<f64>,
}

impl Default for Machine {
    fn default() -> Self {
        Self::new()
    }
}

impl Machine {
    /// When the clock of the change under way started (seconds), once it has.
    #[cfg(test)]
    pub fn started_at(&self) -> Option<f64> {
        (self.stage == Stage::Animating).then_some(self.anim_start)
    }

    pub fn new() -> Self {
        Self { stage: Stage::Idle, now: 0.0, cur: None, asked: 0.0, since: 0.0, anim_start: 0.0, frozen: false, pending_set: None, set_id: None, called: None, reveal_at: 0.0, live_at: None }
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    pub fn current(&self) -> Option<&Request> {
        self.cur.as_ref()
    }

    /// Whether anything needs frames or a tick (nothing ticks at rest).
    pub fn busy(&self) -> bool {
        self.stage != Stage::Idle || self.pending_set.is_some()
    }

    /// Whether the desktop shows the last picture asked for: the paper does
    /// once its transition is over.
    pub fn shell_ready(&self) -> bool {
        self.stage == Stage::Idle
    }

    /// The progress of the transition (or of the fade to the item under its
    /// still), 0 to 1, linear.
    pub fn progress(&self) -> f64 {
        match self.stage {
            Stage::Idle => 1.0,
            Stage::Decoding | Stage::Holding | Stage::Priming | Stage::Waking => 0.0,
            Stage::Revealing => ((self.now - self.since) / REVEAL).clamp(0.0, 1.0),
            Stage::Animating => self.progress_at(self.now),
        }
    }

    fn progress_at(&self, now: f64) -> f64 {
        let Some(cur) = &self.cur else { return 1.0 };
        ((now - self.anim_start) / cur.duration.max(1e-6)).clamp(0.0, 1.0)
    }

    pub fn step(&mut self, event: Event, now: f64) -> Vec<Command> {
        self.now = self.now.max(now);
        let mut out = Vec::new();
        match event {
            Event::Want(r) => self.want(r, &mut out),
            Event::Decoded(id) => {
                if self.stage == Stage::Decoding && self.is_cur(id) {
                    let cur = self.cur.clone().unwrap_or_else(|| unreachable!());
                    if cur.instant() {
                        self.issue_set(&mut out);
                        self.call_engine(&mut out);
                        self.land(&mut out);
                    } else if cur.engine == Some(super::live::Step::First) {
                        // Opened under the paper, which holds the old picture.
                        self.stage = Stage::Holding;
                        self.since = self.now;
                        self.call_engine(&mut out);
                    } else {
                        self.prime(&mut out);
                    }
                }
            }
            Event::DecodeFailed(id, why) => {
                if self.stage == Stage::Decoding && self.is_cur(id) {
                    out.push(Command::Failed(id, why));
                    self.cur = None;
                    self.stage = Stage::Idle;
                    if std::mem::take(&mut self.frozen) {
                        out.push(Command::Unfreeze);
                    }
                }
            }
            Event::LiveReleased(id) => {
                if self.stage == Stage::Holding && self.is_cur(id) {
                    self.prime(&mut out);
                } else if self.stage == Stage::Waking && self.is_cur(id) {
                    self.reveal_at = self.reveal_at.min(self.now + WAKE_MARGIN);
                } else if self.stage == Stage::Animating && self.is_cur(id) {
                    self.live_at.get_or_insert(self.now + WAKE_MARGIN);
                }
            }
            Event::Primed(id) => {
                if self.stage == Stage::Priming && self.is_cur(id) {
                    self.animate(&mut out);
                }
            }
            Event::Set { id, ok } => {
                if !ok && self.set_id == Some(id) {
                    out.push(Command::Failed(id, "Windows didn't take the picture".into()));
                }
            }
            Event::Abrupt => self.abrupt(&mut out),
            Event::Tick => {}
        }
        self.advance(&mut out);
        out
    }

    fn is_cur(&self, id: u64) -> bool {
        self.cur.as_ref().is_some_and(|c| c.id == id)
    }

    fn want(&mut self, r: Request, out: &mut Vec<Command>) {
        // A newer change supersedes the set a run had waiting.
        self.pending_set = None;
        match self.stage {
            Stage::Idle | Stage::Decoding | Stage::Holding => {}
            Stage::Priming | Stage::Animating | Stage::Waking | Stage::Revealing => {
                // At once, wherever it is: the frame as it is now becomes the
                // old side (a run of presses skims).
                out.push(Command::Freeze);
                self.frozen = true;
            }
        }
        self.asked = self.now;
        self.since = self.now;
        self.stage = Stage::Decoding;
        out.push(Command::Decode(r.clone()));
        self.cur = Some(r);
    }

    /// The clock starts.
    fn animate(&mut self, out: &mut Vec<Command>) {
        self.stage = Stage::Animating;
        self.anim_start = self.now;
        self.live_at = None;
        self.frozen = false;
        self.issue_set(out);
    }

    /// How far the new side of the transition is the item itself rather than
    /// its still (0 to 1, linear).
    pub fn live_share(&self) -> f64 {
        match (self.stage, self.live_at, &self.cur) {
            (Stage::Animating, Some(at), Some(c)) if c.blends => ((self.now - at) / REVEAL).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }

    /// The old side is the old item itself, seen through the paper: the new
    /// one is opened once the transition is over.
    pub fn open_late(&mut self) {
        if let Some(c) = self.cur.as_mut() {
            (c.blends, c.early) = (false, false);
        }
    }

    fn prime(&mut self, out: &mut Vec<Command>) {
        let Some(id) = self.cur.as_ref().map(|c| c.id) else { return };
        self.stage = Stage::Priming;
        self.since = self.now;
        out.push(Command::Prime(id));
    }

    /// Windows is told, now or once the run's delay is out.
    fn issue_set(&mut self, out: &mut Vec<Command>) {
        let Some(cur) = self.cur.clone() else { return };
        if self.set_id == Some(cur.id) {
            return;
        }
        let due = self.asked + cur.set_delay;
        if self.now >= due {
            self.pending_set = None;
            self.set_id = Some(cur.id);
            out.push(Command::Set(cur));
        } else {
            self.pending_set = Some((cur, due));
        }
    }

    /// Calls Wallpaper Engine for the change under way, once.
    fn call_engine(&mut self, out: &mut Vec<Command>) {
        let Some(cur) = self.cur.as_ref().filter(|c| c.engine.is_some()) else { return };
        if self.called.is_some_and(|(id, _)| id == cur.id) {
            return;
        }
        self.called = Some((cur.id, self.now));
        out.push(Command::Engine(cur.id));
    }

    fn land(&mut self, out: &mut Vec<Command>) {
        let Some(done) = self.cur.take() else { return };
        self.stage = Stage::Idle;
        self.frozen = false;
        out.push(Command::Land(done.id));
        if done.engine == Some(super::live::Step::AtEnd) {
            // The old item played on under the paper: it goes now, unseen.
            self.cur = Some(done.clone());
            self.call_engine(out);
            self.cur = None;
        }
        out.push(Command::Finished(done.id));
    }

    fn advance(&mut self, out: &mut Vec<Command>) {
        if let Some((r, due)) = self.pending_set.clone()
            && self.now >= due
        {
            self.pending_set = None;
            self.set_id = Some(r.id);
            out.push(Command::Set(r));
        }
        match self.stage {
            Stage::Decoding => {
                if self.now >= self.since + DECODE_LIMIT
                    && let Some(cur) = self.cur.take()
                {
                    out.push(Command::Failed(cur.id, "The picture took too long to open".into()));
                    self.stage = Stage::Idle;
                    if std::mem::take(&mut self.frozen) {
                        out.push(Command::Unfreeze);
                    }
                }
            }
            Stage::Holding => {
                if self.now >= self.since + self.cur.as_ref().map_or(LIVE_LIMIT, |r| r.first_frame) {
                    self.prime(out);
                }
            }
            Stage::Priming => {
                if self.now >= self.since + PRIME_CAP {
                    // Never shown (a hidden window): the clock starts anyway.
                    self.animate(out);
                }
            }
            Stage::Animating => {
                let into_item = self.cur.clone().filter(|c| c.engine == Some(super::live::Step::After));
                // Opened as the transition plays (a quick run: once it rests).
                if into_item.as_ref().is_some_and(|c| c.early && self.now >= self.asked + c.set_delay) {
                    self.call_engine(out);
                }
                if self.progress_at(self.now) >= 1.0 {
                    if let Some(cur) = into_item {
                        self.call_engine(out);
                        self.stage = Stage::Waking;
                        self.since = self.now;
                        let called = self.called.map_or(self.now, |(_, at)| at);
                        self.reveal_at = self.live_at.unwrap_or((called + cur.first_frame).max(self.now));
                        if cur.blends && self.now >= self.reveal_at {
                            // Part of the way there: the fade goes on from that.
                            self.stage = Stage::Revealing;
                            self.since = self.reveal_at;
                        }
                        out.push(Command::Wake(cur.id));
                    } else {
                        self.land(out);
                    }
                }
            }
            Stage::Waking => {
                if self.now >= self.reveal_at {
                    self.stage = Stage::Revealing;
                    self.since = self.now;
                }
            }
            Stage::Revealing => {
                if self.progress() >= 1.0 {
                    self.land(out);
                }
            }
            Stage::Idle => {}
        }
    }

    /// Sleep, lock or a screen change: the change lands now, and Windows and
    /// Wallpaper Engine are told now.
    fn abrupt(&mut self, out: &mut Vec<Command>) {
        match self.stage {
            Stage::Idle => {}
            Stage::Decoding => {
                // Not decoded yet: it lands at once when it is.
                if let Some(c) = self.cur.as_mut() {
                    c.duration = 0.0;
                    c.set_delay = 0.0;
                }
            }
            Stage::Holding | Stage::Priming | Stage::Animating | Stage::Waking | Stage::Revealing => {
                if let Some(c) = self.cur.as_mut() {
                    c.set_delay = 0.0;
                }
                self.issue_set(out);
                if self.cur.as_ref().is_some_and(|c| matches!(c.engine, Some(super::live::Step::First | super::live::Step::After))) {
                    self.call_engine(out);
                }
                self.land(out);
            }
        }
        if let Some((r, _)) = self.pending_set.take() {
            self.set_id = Some(r.id);
            out.push(Command::Set(r));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::live::Step;
    use super::*;

    fn req(id: u64, duration: f64) -> Request {
        Request { id, path: format!("p{id}.jpg"), duration, taker: Taker::Desktop, set_delay: 0.0, engine: None, first_frame: LIVE_LIMIT, blends: true, early: true }
    }

    /// Runs the machine with a fake wall: decodes come back after `decode`
    /// seconds, progress 0 is on every screen `prime` seconds after it is
    /// asked for, and Wallpaper Engine draws `engine` seconds after a call.
    struct Fake {
        m: Machine,
        now: f64,
        log: Vec<(f64, Command)>,
        decode: f64,
        prime: f64,
        engine: f64,
        pending: Vec<(f64, Event)>,
    }

    impl Fake {
        fn new(decode: f64, prime: f64) -> Self {
            Self { m: Machine::new(), now: 0.0, log: Vec::new(), decode, prime, engine: f64::INFINITY, pending: Vec::new() }
        }

        fn feed(&mut self, e: Event) {
            for c in self.m.step(e, self.now) {
                match &c {
                    Command::Decode(r) => self.pending.push((self.now + self.decode, Event::Decoded(r.id))),
                    Command::Prime(id) => self.pending.push((self.now + self.prime, Event::Primed(*id))),
                    Command::Set(r) => self.pending.push((self.now + 0.003, Event::Set { id: r.id, ok: true })),
                    Command::Engine(id) if self.engine.is_finite() => self.pending.push((self.now + self.engine, Event::LiveReleased(*id))),
                    _ => {}
                }
                self.log.push((self.now, c));
            }
        }

        fn run_until(&mut self, t: f64) {
            while self.now < t {
                self.now = (self.now + 0.001).min(t);
                let due: Vec<Event> = {
                    let now = self.now;
                    let (d, keep): (Vec<_>, Vec<_>) = self.pending.drain(..).partition(|(at, _)| *at <= now);
                    self.pending = keep;
                    d.into_iter().map(|(_, e)| e).collect()
                };
                for e in due {
                    self.feed(e);
                }
                self.feed(Event::Tick);
            }
        }

        fn when(&self, f: impl Fn(&Command) -> bool) -> Option<f64> {
            self.log.iter().find(|(_, c)| f(c)).map(|(t, _)| *t)
        }

        fn count(&self, f: impl Fn(&Command) -> bool) -> usize {
            self.log.iter().filter(|(_, c)| f(c)).count()
        }
    }

    #[test]
    fn setup_is_never_part_of_the_duration() {
        // A slow decode and a slow first present: the transition still runs
        // its whole 0.6 s from the moment every screen showed progress 0.
        let mut f = Fake::new(0.3, 0.05);
        f.feed(Event::Want(req(1, 0.6)));
        f.run_until(0.2);
        assert_eq!(f.m.stage(), Stage::Decoding);
        assert_eq!(f.m.progress(), 0.0, "the old picture stays until the new one is ready");
        f.run_until(0.32);
        assert_eq!(f.m.stage(), Stage::Priming);
        assert_eq!(f.m.progress(), 0.0);
        f.run_until(2.0);
        let primed = f.when(|c| matches!(c, Command::Prime(1))).unwrap();
        let set = f.when(|c| matches!(c, Command::Set(_))).unwrap();
        let land = f.when(|c| matches!(c, Command::Land(1))).unwrap();
        let start = primed + 0.05;
        assert!((set - start).abs() < 0.002, "Windows told as the clock starts: {set}");
        assert!((land - (start + 0.6)).abs() < 0.003, "lands exactly the duration after the clock started: {land}");
        assert!(f.when(|c| matches!(c, Command::Finished(1))).is_some());
        assert!(!f.m.busy() && f.m.shell_ready());
    }

    #[test]
    fn progress_is_linear_from_the_clock() {
        let mut m = Machine::new();
        m.step(Event::Want(req(1, 1.0)), 0.0);
        m.step(Event::Decoded(1), 0.1);
        assert_eq!(m.progress(), 0.0);
        m.step(Event::Primed(1), 0.3);
        assert_eq!(m.started_at(), Some(0.3));
        for (t, p) in [(0.3, 0.0), (0.55, 0.25), (0.8, 0.5), (1.05, 0.75)] {
            m.step(Event::Tick, t);
            assert!((m.progress() - p).abs() < 1e-9, "{t}: {}", m.progress());
        }
    }

    #[test]
    fn a_hidden_paper_never_holds_the_clock() {
        let mut f = Fake::new(0.01, f64::INFINITY);
        f.feed(Event::Want(req(1, 0.5)));
        f.run_until(1.0);
        let animating = f.when(|c| matches!(c, Command::Set(_))).unwrap();
        assert!((animating - (0.01 + PRIME_CAP)).abs() < 0.003, "{animating}");
        assert!(f.when(|c| matches!(c, Command::Land(1))).is_some());
    }

    #[test]
    fn a_picture_that_wont_open_never_moves_or_sets() {
        let mut m = Machine::new();
        m.step(Event::Want(req(1, 0.5)), 0.0);
        let out = m.step(Event::DecodeFailed(1, "bad".into()), 0.1);
        assert_eq!(out, vec![Command::Failed(1, "bad".into())]);
        assert_eq!(m.stage(), Stage::Idle);
        let mut m = Machine::new();
        m.step(Event::Want(req(1, 0.5)), 0.0);
        let out = m.step(Event::Tick, DECODE_LIMIT + 0.1);
        assert!(matches!(out.as_slice(), [Command::Failed(1, _)]), "{out:?}");
    }

    #[test]
    fn a_newer_change_freezes_the_frame_and_starts_from_it() {
        let mut f = Fake::new(0.02, 0.016);
        f.feed(Event::Want(req(1, 0.6)));
        f.run_until(0.3);
        assert_eq!(f.m.stage(), Stage::Animating);
        f.feed(Event::Want(req(2, 0.6)));
        assert_eq!(f.log.iter().rev().take(2).map(|(_, c)| c.clone()).collect::<Vec<_>>(), vec![Command::Decode(req(2, 0.6)), Command::Freeze]);
        f.run_until(2.0);
        assert_eq!(f.count(|c| matches!(c, Command::Land(1))), 0, "the first never lands");
        assert_eq!(f.count(|c| matches!(c, Command::Land(2))), 1);
        assert_eq!(f.count(|c| matches!(c, Command::Finished(_))), 1);
    }

    #[test]
    fn a_failure_after_a_freeze_puts_a_still_back() {
        let mut m = Machine::new();
        m.step(Event::Want(req(1, 0.6)), 0.0);
        m.step(Event::Decoded(1), 0.01);
        m.step(Event::Primed(1), 0.02);
        m.step(Event::Want(req(2, 0.6)), 0.2);
        let out = m.step(Event::DecodeFailed(2, "bad".into()), 0.3);
        assert_eq!(out, vec![Command::Failed(2, "bad".into()), Command::Unfreeze]);
    }

    #[test]
    fn a_quick_run_of_next_sets_only_where_it_rests() {
        let mut f = Fake::new(0.01, 0.016);
        for (i, t) in [(1u64, 0.0), (2, 0.15), (3, 0.3)] {
            f.run_until(t);
            f.feed(Event::Want(Request { set_delay: 0.6, ..req(i, 0.4) }));
        }
        f.run_until(3.0);
        let sets: Vec<u64> = f.log.iter().filter_map(|(_, c)| if let Command::Set(r) = c { Some(r.id) } else { None }).collect();
        assert_eq!(sets, vec![3], "only where the run rests");
        let set = f.when(|c| matches!(c, Command::Set(_))).unwrap();
        assert!((set - 0.9).abs() < 0.003, "its delay after it was asked: {set}");
        assert!(!f.m.busy(), "nothing left to do");
    }

    #[test]
    fn into_an_item_the_paper_holds_until_its_first_frame() {
        let mut f = Fake::new(0.02, 0.016);
        f.engine = 0.4;
        f.feed(Event::Want(Request { engine: Some(Step::First), ..req(1, 0.6) }));
        f.run_until(3.0);
        let engine = f.when(|c| matches!(c, Command::Engine(1))).unwrap();
        let prime = f.when(|c| matches!(c, Command::Prime(1))).unwrap();
        let land = f.when(|c| matches!(c, Command::Land(1))).unwrap();
        assert!((engine - 0.02).abs() < 0.002, "called once decoded: {engine}");
        assert!((prime - 0.42).abs() < 0.002, "the transition waits for the first frame: {prime}");
        assert!((land - (prime + 0.016 + 0.6)).abs() < 0.003, "{land}");
        assert_eq!(f.count(|c| matches!(c, Command::Engine(_))), 1);
    }

    #[test]
    fn an_item_that_draws_in_time_is_live_before_the_transition_ends() {
        let mut f = Fake::new(0.02, 0.016);
        f.engine = 0.4;
        f.feed(Event::Want(Request { engine: Some(Step::After), ..req(1, 1.5) }));
        f.run_until(0.3);
        assert_eq!((f.m.stage(), f.m.live_share()), (Stage::Animating, 0.0), "its still until it draws");
        let called = f.when(|c| *c == Command::Engine(1)).unwrap();
        assert!((called - 0.036).abs() < 0.003, "opened as the transition starts: {called}");
        f.run_until(called + 0.4 + WAKE_MARGIN + REVEAL * 0.5);
        assert!((f.m.live_share() - 0.5).abs() < 0.02, "{}", f.m.live_share());
        f.run_until(1.2);
        assert_eq!((f.m.stage(), f.m.live_share()), (Stage::Animating, 1.0));
        f.run_until(5.0);
        let land = f.when(|c| *c == Command::Land(1)).unwrap();
        assert!((land - 1.536).abs() < 0.005, "it lands with the transition: {land}");
        assert!(!f.m.busy());
    }

    #[test]
    fn an_item_half_in_as_the_transition_ends_comes_the_rest_of_the_way() {
        let mut f = Fake::new(0.02, 0.016);
        f.engine = 0.2;
        f.feed(Event::Want(Request { engine: Some(Step::After), ..req(1, 0.6) }));
        let at = 0.036 + 0.2 + WAKE_MARGIN;
        f.run_until(0.63);
        let share = f.m.live_share();
        f.run_until(0.645);
        assert_eq!(f.m.stage(), Stage::Revealing);
        assert!((f.m.progress() - (0.645 - at) / REVEAL).abs() < 0.02 && f.m.progress() >= share, "on from {share}: {}", f.m.progress());
        f.run_until(2.0);
        let land = f.when(|c| *c == Command::Land(1)).unwrap();
        assert!((land - (at + REVEAL)).abs() < 0.005, "{land}");
    }

    #[test]
    fn into_an_item_seen_through_the_paper_it_opens_after() {
        let mut f = Fake::new(0.02, 0.016);
        f.engine = 0.4;
        f.feed(Event::Want(Request { engine: Some(Step::After), ..req(1, 0.6) }));
        f.m.open_late();
        f.run_until(5.0);
        let at = |c: Command| f.when(|x| *x == c).unwrap();
        let (prime, wake, engine, land) = (at(Command::Prime(1)), at(Command::Wake(1)), at(Command::Engine(1)), at(Command::Land(1)));
        assert!((prime - 0.02).abs() < 0.002, "nothing waits for Wallpaper Engine: {prime}");
        assert!((wake - (prime + 0.016 + 0.6)).abs() < 0.003, "{wake}");
        assert_eq!(wake, engine, "opened under its still");
        assert!((land - (engine + 0.4 + WAKE_MARGIN + REVEAL)).abs() < 0.005, "{land}");
        assert_eq!(f.count(|c| matches!(c, Command::Engine(_))), 1);
        assert!(!f.m.busy());
    }

    #[test]
    fn a_quick_run_of_items_opens_only_the_one_it_rests_on() {
        let mut f = Fake::new(0.01, 0.016);
        f.engine = 0.3;
        for (i, t) in [(1u64, 0.0), (2, 0.3), (3, 0.6)] {
            f.run_until(t);
            f.feed(Event::Want(Request { set_delay: 0.6, engine: Some(Step::After), ..req(i, 0.5) }));
        }
        f.run_until(5.0);
        let opened: Vec<u64> = f.log.iter().filter_map(|(_, c)| if let Command::Engine(id) = c { Some(*id) } else { None }).collect();
        assert_eq!(opened, vec![3]);
        assert_eq!(f.count(|c| matches!(c, Command::Freeze)), 2, "each goes on from the frame the last was at");
        // Pressed again while the item wakes, or fades in: from its still.
        for stage in [Stage::Waking, Stage::Revealing] {
            let id = 10 + stage as u64;
            f.feed(Event::Want(Request { engine: Some(Step::After), ..req(id, 0.5) }));
            while f.m.stage() != stage {
                f.run_until(f.now + 0.01);
            }
            f.feed(Event::Want(req(id + 10, 0.5)));
            assert!(f.log.iter().rev().take(2).any(|(_, c)| *c == Command::Freeze), "{stage:?}");
            f.run_until(f.now + 3.0);
            assert!(!f.m.busy());
        }
    }

    #[test]
    fn locked_while_an_item_wakes_lands_at_once() {
        for (t, calls) in [(0.3, 1), (0.8, 1)] {
            let mut f = Fake::new(0.01, 0.016);
            f.feed(Event::Want(Request { engine: Some(Step::After), ..req(1, 0.5) }));
            f.run_until(t);
            f.feed(Event::Abrupt);
            assert!(!f.m.busy());
            assert_eq!((f.count(|c| matches!(c, Command::Engine(1))), f.count(|c| matches!(c, Command::Land(1)))), (calls, 1), "at {t}");
        }
    }

    #[test]
    fn a_silent_wallpaper_engine_is_revealed_after_the_cap() {
        let mut f = Fake::new(0.02, 0.016);
        f.feed(Event::Want(Request { engine: Some(Step::First), ..req(1, 0.6) }));
        f.run_until(3.0);
        let prime = f.when(|c| matches!(c, Command::Prime(1))).unwrap();
        assert!((prime - (0.02 + LIVE_LIMIT)).abs() < 0.002, "{prime}");
    }

    #[test]
    fn out_of_an_item_it_closes_once_the_paper_holds_the_new_still() {
        let mut f = Fake::new(0.02, 0.016);
        f.feed(Event::Want(Request { engine: Some(Step::AtEnd), ..req(1, 0.6) }));
        f.run_until(3.0);
        let land = f.when(|c| matches!(c, Command::Land(1))).unwrap();
        let engine = f.when(|c| matches!(c, Command::Engine(1))).unwrap();
        assert_eq!(land, engine, "at the end");
        let order: Vec<&Command> = f.log.iter().map(|(_, c)| c).filter(|c| matches!(c, Command::Land(_) | Command::Engine(_) | Command::Finished(_))).collect();
        assert_eq!(order, vec![&Command::Land(1), &Command::Engine(1), &Command::Finished(1)]);
    }

    #[test]
    fn abrupt_lands_now_and_tells_everyone() {
        let mut m = Machine::new();
        m.step(Event::Want(Request { set_delay: 0.6, engine: Some(Step::AtEnd), ..req(1, 0.6) }), 0.0);
        m.step(Event::Decoded(1), 0.01);
        m.step(Event::Primed(1), 0.02);
        let out = m.step(Event::Abrupt, 0.1);
        assert_eq!(out, vec![Command::Set(Request { set_delay: 0.0, engine: Some(Step::AtEnd), ..req(1, 0.6) }), Command::Land(1), Command::Engine(1), Command::Finished(1)]);
        assert!(!m.busy());
        // Before it is decoded: it lands at once when it is.
        let mut m = Machine::new();
        m.step(Event::Want(req(2, 0.6)), 0.0);
        assert!(m.step(Event::Abrupt, 0.01).is_empty());
        let out = m.step(Event::Decoded(2), 0.02);
        assert_eq!(out, vec![Command::Set(Request { duration: 0.0, ..req(2, 0.6) }), Command::Land(2), Command::Finished(2)]);
    }

    #[test]
    fn an_instant_change_sets_and_lands_at_once() {
        let mut m = Machine::new();
        m.step(Event::Want(Request { engine: Some(Step::First), ..req(1, 0.0) }), 0.0);
        let out = m.step(Event::Decoded(1), 0.05);
        assert_eq!(out, vec![Command::Set(Request { engine: Some(Step::First), ..req(1, 0.0) }), Command::Engine(1), Command::Land(1), Command::Finished(1)]);
    }

    #[test]
    fn a_refused_set_is_reported_and_nothing_waits_for_one() {
        let mut m = Machine::new();
        m.step(Event::Want(req(1, 0.3)), 0.0);
        m.step(Event::Decoded(1), 0.01);
        m.step(Event::Primed(1), 0.02);
        let out = m.step(Event::Set { id: 1, ok: false }, 0.03);
        assert_eq!(out, vec![Command::Failed(1, "Windows didn't take the picture".into())]);
        let out = m.step(Event::Tick, 0.4);
        assert!(out.contains(&Command::Land(1)), "the paper lands on time whatever Windows does");
    }
}
