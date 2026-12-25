//! The device thread: connects to the dial, forwards its messages to the UI
//! thread and reconnects when the dial wakes. While the dial sleeps it blocks
//! on a device-arrival notification, so it costs nothing.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use nightsky_device::{ArrivalWatcher, Dial, DialEvent, DialHandle, Error, Hid, Transport};
use nightsky_protocol::{Command, Message};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::app::{WM_APP_AWAKE, WM_APP_DIAL, WM_APP_STATUS};
use crate::log;

/// Just after the dial wakes, Windows lists it before it can take commands, and
/// the knob changes the volume by itself until a session starts. So a failed
/// connect is tried again quickly at first.
const QUICK_RETRY: Duration = Duration::from_millis(200);
const QUICK_RETRIES: u32 = 25;
const SLOW_RETRY: Duration = Duration::from_secs(5);
/// With no dial to be seen, how long to wait without any news of one.
const ARRIVAL_SAFETY_NET: Duration = Duration::from_secs(300);
/// Windows doesn't always say it woke (S6). Past this long, the dial is taken
/// back anyway. Sleep doesn't count towards it unless Windows' clocks say so,
/// and then coming back a little early costs nothing.
const SUSPEND_LIMIT: Duration = Duration::from_secs(60);
/// Other news from Windows only counts as waking up after this long: some of
/// it comes along with going to sleep.
const STIRRED_AFTER: Duration = Duration::from_secs(10);
/// How long going to sleep waits for the dial to be handed back. Sleep would
/// freeze the write half-way, and the dial would stay out of reach of its keys.
const HAND_BACK_LIMIT: Duration = Duration::from_millis(500);

pub struct Shared<T: Transport = Hid> {
    queue: Mutex<Vec<(Instant, Message)>>,
    handle: Mutex<Option<DialHandle<T>>>,
    watcher: ArrivalWatcher,
    pub connected: AtomicBool,
    /// Counts sessions, so a drop and reconnect too quick to see in `connected`
    /// still shows.
    pub session: AtomicU64,
    pub paused: AtomicBool,
    /// Since when the computer sleeps or the session ends: the dial stays
    /// handed back until it wakes.
    suspended: Mutex<Option<Instant>>,
    stop: AtomicBool,
    /// Last battery percentage the dial pushed (255 = unknown).
    pub battery: AtomicU8,
}

impl<T: Transport> Shared<T> {
    pub fn new() -> std::io::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            queue: Mutex::new(Vec::new()),
            handle: Mutex::new(None),
            watcher: ArrivalWatcher::new()?,
            connected: AtomicBool::new(false),
            session: AtomicU64::new(0),
            paused: AtomicBool::new(false),
            suspended: Mutex::new(None),
            stop: AtomicBool::new(false),
            battery: AtomicU8::new(u8::MAX),
        }))
    }

    /// Messages received since the last call, with their arrival time.
    pub fn take_messages(&self) -> Vec<(Instant, Message)> {
        std::mem::take(&mut *self.queue.lock().unwrap_or_else(|p| p.into_inner()))
    }

    pub fn send(&self, command: Command) {
        if let Some(handle) = self.handle.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
            if let Err(e) = handle.send(command) {
                log::warn(format!("send failed: {e}"));
            }
        }
    }

    /// Hands the dial back to its stored shortcuts and stays away until resumed.
    pub fn pause(&self) {
        self.paused.store(true, Ordering::Release);
        self.hand_back();
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::Release);
        self.watcher.wake();
    }

    /// The computer is going to sleep or signing out: hands the dial back and
    /// stays away (the dial is still there, so it would reconnect at once).
    pub fn suspend(&self) {
        *self.suspended.lock().unwrap_or_else(|p| p.into_inner()) = Some(Instant::now());
        if let Some(handle) = self.hand_back() {
            handle.wait_for_shut_down(HAND_BACK_LIMIT);
        }
    }

    /// Awake again: connects unless paused.
    pub fn wake(&self) {
        *self.suspended.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self.watcher.wake();
    }

    /// Windows said something that means it's awake. True if that ended a
    /// suspension no resume message ended.
    pub fn stirred(&self) -> bool {
        let woke = past(self.suspended_since(), Instant::now(), STIRRED_AFTER);
        if woke {
            self.wake();
        }
        woke
    }

    fn suspended_since(&self) -> Option<Instant> {
        *self.suspended.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn away(&self) -> bool {
        self.paused.load(Ordering::Acquire) || self.suspended_since().is_some()
    }

    /// How long to wait while away: paused has no end, suspended does.
    fn wait_while_away(&self) -> Option<Duration> {
        self.suspended_since().map(|since| SUSPEND_LIMIT.saturating_sub(since.elapsed()))
    }

    /// Hands the dial back to its stored shortcuts; gives the session it ended.
    fn hand_back(&self) -> Option<DialHandle<T>> {
        let handle = self.handle.lock().unwrap_or_else(|p| p.into_inner()).clone()?;
        // Leave the knob with the firmware's own full click feel.
        let _ = handle.send(Command::SetMotorStrength(255));
        handle.shut_down();
        Some(handle)
    }

    pub fn shut_down(&self) {
        self.stop.store(true, Ordering::Release);
        self.hand_back();
        self.watcher.wake();
    }
}

/// Whether what began at `since` has gone on for `limit`.
fn past(since: Option<Instant>, now: Instant, limit: Duration) -> bool {
    since.is_some_and(|at| now.saturating_duration_since(at) >= limit)
}

fn post(hwnd: isize, message: u32) {
    // SAFETY: posting to our own window; a failure only loses a wake-up.
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as *mut _)), message, WPARAM(0), LPARAM(0));
    }
}

/// What the device thread reaches for outside itself: the dial, the app's
/// window, and the wait for a HID arrival. Tests stand in for all three.
trait Outside<T: Transport> {
    fn connect(&mut self) -> Result<Dial<T>, Error>;
    fn post(&self, message: u32);
    fn clear_arrivals(&self);
    fn wait_for_arrival(&self, timeout: Option<Duration>);
}

/// The real dial and the real window.
struct Windows {
    shared: Arc<Shared>,
    hwnd: isize,
}

impl Outside<Hid> for Windows {
    fn connect(&mut self) -> Result<Dial, Error> {
        Dial::connect()
    }

    fn post(&self, message: u32) {
        post(self.hwnd, message);
    }

    fn clear_arrivals(&self) {
        self.shared.watcher.clear();
    }

    fn wait_for_arrival(&self, timeout: Option<Duration>) {
        self.shared.watcher.wait(timeout);
    }
}

pub fn spawn(shared: Arc<Shared>, hwnd: isize) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new().name("nightsky-device".into()).stack_size(128 * 1024).spawn(move || {
        let mut outside = Windows { shared: shared.clone(), hwnd };
        run(&shared, &mut outside);
    })
}

fn run<T: Transport>(shared: &Shared<T>, outside: &mut impl Outside<T>) {
    let mut announced_wait = false;
    let mut failures = 0;
    let mut failing_since: Option<Instant> = None;
    while !shared.stop.load(Ordering::Acquire) {
        if shared.away() {
            outside.wait_for_arrival(shared.wait_while_away());
            if past(shared.suspended_since(), Instant::now(), SUSPEND_LIMIT) {
                log::warn("Windows never said it woke, taking the dial back");
                shared.wake();
                outside.post(WM_APP_AWAKE);
            }
            continue;
        }
        outside.clear_arrivals();
        // A shut-down's wake-up may be what that just cleared.
        if shared.stop.load(Ordering::Acquire) {
            break;
        }
        match outside.connect() {
            Ok(mut dial) => {
                announced_wait = false;
                if let Some(since) = failing_since.take() {
                    let waited = since.elapsed().as_millis();
                    log::info(format!("connect worked after {failures} failed tries, {waited} ms"));
                }
                failures = 0;
                *shared.handle.lock().unwrap_or_else(|p| p.into_inner()) = Some(dial.handle());
                shared.session.fetch_add(1, Ordering::AcqRel);
                shared.connected.store(true, Ordering::Release);
                log::info("dial connected");
                outside.post(WM_APP_STATUS);
                // Re-check after publishing the handle: a pause or shutdown that
                // raced with connecting must still hand the dial back.
                if shared.away() || shared.stop.load(Ordering::Acquire) {
                    dial.handle().shut_down();
                }
                loop {
                    match dial.recv() {
                        DialEvent::Message(Message::Battery { percent: Some(p), .. }) => {
                            if shared.battery.swap(p, Ordering::AcqRel) != p {
                                outside.post(WM_APP_STATUS);
                            }
                        }
                        DialEvent::Message(Message::HeartbeatAck { .. }) => {}
                        DialEvent::Message(Message::Nap(napping)) => {
                            log::info(if napping { "dial napped" } else { "dial woke from its nap" });
                            // Don't leave the session up to the next beat.
                            if !napping {
                                if let Err(e) = dial.send(Command::Heartbeat { online: true }) {
                                    log::warn(format!("heartbeat after the nap failed: {e}"));
                                }
                            }
                        }
                        DialEvent::HeartbeatFailed(code) => log::warn(format!("heartbeat failed, Windows error {code}")),
                        DialEvent::WriteFailed(code) => log::warn(format!("a command to the dial failed, Windows error {code}")),
                        DialEvent::Message(m) => {
                            let mut queue = shared.queue.lock().unwrap_or_else(|p| p.into_inner());
                            let wake = queue.is_empty();
                            queue.push((Instant::now(), m));
                            drop(queue);
                            if wake {
                                outside.post(WM_APP_DIAL);
                            }
                        }
                        DialEvent::Disconnected => break,
                    }
                }
                *shared.handle.lock().unwrap_or_else(|p| p.into_inner()) = None;
                shared.connected.store(false, Ordering::Release);
                log::info("dial disconnected");
                outside.post(WM_APP_STATUS);
            }
            Err(Error::NotFound) => {
                // Gone for now: when it's back, it's just woken again.
                failures = 0;
                failing_since = None;
                if !announced_wait {
                    log::info("waiting for the dial");
                    announced_wait = true;
                }
                // Woken by any HID arrival; the timeout is only a safety net.
                outside.wait_for_arrival(Some(ARRIVAL_SAFETY_NET));
            }
            Err(e) => {
                if failures == 0 || failures >= QUICK_RETRIES {
                    log::warn(format!("connect failed: {e}"));
                }
                failing_since.get_or_insert_with(Instant::now);
                failures += 1;
                let retry = if failures <= QUICK_RETRIES { QUICK_RETRY } else { SLOW_RETRY };
                outside.wait_for_arrival(Some(retry));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use nightsky_device::fake::FakeDial;
    use nightsky_protocol::Control;

    use super::*;
    use crate::app::WM_APP_AWAKE;

    const BEAT: Command = Command::Heartbeat { online: true };
    const HAND_BACK: Command = Command::Heartbeat { online: false };
    /// Windows' "the device is not connected".
    const NOT_CONNECTED: i32 = 1167;
    const KEY_DOWN: [u8; 4] = [0x8B, 0x10, 0x02, 0x01];
    const KEY_UP: [u8; 4] = [0x8B, 0x10, 0x02, 0x00];
    const NAP: [u8; 3] = [0x8B, 0x0D, 0x01];
    const WOKE: [u8; 3] = [0x8B, 0x0D, 0x00];

    fn battery(percent: u8) -> [u8; 6] {
        [0x0B, 0x7B, 0xC7, 0x0F, 0x00, percent]
    }

    fn fake_shared() -> Arc<Shared<FakeDial>> {
        Shared::new().unwrap()
    }

    /// One try at connecting.
    enum Try {
        Fails,
        NotThere,
        /// Connects; the fake then does what the function says.
        Dial(FakeDial, fn(&FakeDial)),
    }

    /// A session that ends as soon as it's up.
    fn brief(fake: &FakeDial) -> Try {
        Try::Dial(fake.clone(), |fake| fake.fail_read(NOT_CONNECTED))
    }

    /// Stands in for the dial and the window, and notes what the thread asked
    /// of them. The thread stops after the last try.
    struct Scripted<'a> {
        shared: &'a Shared<FakeDial>,
        tries: VecDeque<Try>,
        waits: RefCell<Vec<Option<Duration>>>,
        posts: RefCell<Vec<u32>>,
        /// Run during each wait, standing in for the app's other threads.
        during_wait: fn(&Shared<FakeDial>),
        during_clear: fn(&Shared<FakeDial>),
    }

    impl<'a> Scripted<'a> {
        fn new(shared: &'a Shared<FakeDial>, tries: impl IntoIterator<Item = Try>) -> Self {
            let tries = tries.into_iter().collect();
            Self { shared, tries, waits: RefCell::default(), posts: RefCell::default(), during_wait: |_| {}, during_clear: |_| {} }
        }

        fn run(&mut self) {
            let shared = self.shared;
            run(shared, self);
        }

        fn waits(&self) -> Vec<Duration> {
            self.waits.borrow().iter().flatten().copied().collect()
        }

        fn posted(&self, message: u32) -> usize {
            self.posts.borrow().iter().filter(|m| **m == message).count()
        }
    }

    impl Outside<FakeDial> for Scripted<'_> {
        fn connect(&mut self) -> Result<Dial<FakeDial>, Error> {
            let next = self.tries.pop_front().expect("a try");
            if self.tries.is_empty() {
                self.shared.stop.store(true, Ordering::Release);
            }
            match next {
                Try::Fails => Err(Error::Io(std::io::Error::other("not yet"))),
                Try::NotThere => Err(Error::NotFound),
                Try::Dial(fake, then) => {
                    let dial = Dial::over(fake.clone());
                    then(&fake);
                    dial
                }
            }
        }

        fn post(&self, message: u32) {
            self.posts.borrow_mut().push(message);
        }

        fn clear_arrivals(&self) {
            (self.during_clear)(self.shared);
        }

        fn wait_for_arrival(&self, timeout: Option<Duration>) {
            self.waits.borrow_mut().push(timeout);
            (self.during_wait)(self.shared);
        }
    }

    fn fails(tries: usize) -> impl Iterator<Item = Try> {
        (0..tries).map(|_| Try::Fails)
    }

    #[test]
    fn a_suspension_counts_as_stuck_only_once_it_has_lasted() {
        let now = Instant::now();
        let then = now - Duration::from_secs(5);
        assert!(!past(None, now, Duration::ZERO));
        assert!(!past(Some(then), now, Duration::from_secs(10)));
        assert!(past(Some(then), now, Duration::from_secs(5)));
    }

    #[test]
    fn failed_connects_retry_quickly_at_first_then_slowly() {
        let shared = fake_shared();
        let mut outside = Scripted::new(&shared, fails(QUICK_RETRIES as usize + 3));
        outside.run();
        let waits = outside.waits();
        assert_eq!(waits[..QUICK_RETRIES as usize], [QUICK_RETRY; QUICK_RETRIES as usize]);
        assert_eq!(waits[QUICK_RETRIES as usize..], [SLOW_RETRY; 3]);
        assert_eq!(shared.session.load(Ordering::Acquire), 0);
        assert!(!shared.connected.load(Ordering::Acquire));
    }

    #[test]
    fn with_no_dial_to_be_seen_it_waits_for_one_to_arrive() {
        let shared = fake_shared();
        let mut outside = Scripted::new(&shared, [Try::NotThere, Try::NotThere]);
        outside.run();
        assert_eq!(outside.waits(), [ARRIVAL_SAFETY_NET; 2]);
    }

    #[test]
    fn a_session_starts_the_retries_over() {
        let shared = fake_shared();
        let fake = FakeDial::default();
        let tries = fails(QUICK_RETRIES as usize + 1).chain([brief(&fake), Try::Fails]);
        let mut outside = Scripted::new(&shared, tries);
        outside.run();
        assert_eq!(outside.waits().last(), Some(&QUICK_RETRY));
    }

    #[test]
    fn a_dial_that_went_away_gets_quick_retries_when_it_comes_back() {
        let shared = fake_shared();
        let tries = fails(QUICK_RETRIES as usize + 1).chain([Try::NotThere, Try::Fails]);
        let mut outside = Scripted::new(&shared, tries);
        outside.run();
        assert_eq!(outside.waits().last(), Some(&QUICK_RETRY));
    }

    #[test]
    fn a_shut_down_just_before_the_arrivals_clear_is_not_lost() {
        let shared = fake_shared();
        let mut outside = Scripted::new(&shared, [Try::NotThere, Try::Fails]);
        outside.during_clear = |shared| shared.stop.store(true, Ordering::Release);
        outside.run();
        assert_eq!(outside.waits(), []);
    }

    #[test]
    fn each_session_counts_and_says_when_it_starts_and_ends() {
        let shared = fake_shared();
        let (one, two) = (FakeDial::default(), FakeDial::default());
        let mut outside = Scripted::new(&shared, [brief(&one), brief(&two)]);
        outside.run();
        assert_eq!(shared.session.load(Ordering::Acquire), 2);
        assert_eq!(outside.posted(WM_APP_STATUS), 4);
        assert!(!shared.connected.load(Ordering::Acquire));
        assert!(shared.handle.lock().unwrap().is_none());
    }

    #[test]
    fn a_session_that_fails_to_unlock_doesnt_count() {
        let shared = fake_shared();
        let wrong = FakeDial::answering(nightsky_device::fake::Unlock::Wrong);
        let mut outside = Scripted::new(&shared, [Try::Dial(wrong, |_| {})]);
        outside.run();
        assert_eq!(shared.session.load(Ordering::Acquire), 0);
        assert_eq!(outside.waits(), [QUICK_RETRY]);
    }

    #[test]
    fn the_ui_is_woken_once_for_a_batch_of_messages() {
        let shared = fake_shared();
        let fake = FakeDial::default();
        let session = Try::Dial(fake, |fake| {
            fake.deliver(&KEY_DOWN);
            fake.deliver(&KEY_UP);
            fake.fail_read(NOT_CONNECTED);
        });
        let mut outside = Scripted::new(&shared, [session, Try::Fails]);
        outside.run();
        let taken: Vec<_> = shared.take_messages().into_iter().map(|(_, message)| message).collect();
        let key = |pressed| Message::Input { control: Control::TopMiddle, pressed };
        assert_eq!(taken, [key(true), key(false)]);
        assert_eq!(outside.posted(WM_APP_DIAL), 1);
        assert!(shared.take_messages().is_empty());
    }

    #[test]
    fn the_battery_is_kept_and_only_a_change_is_news() {
        let shared = fake_shared();
        let session = Try::Dial(FakeDial::default(), |fake| {
            fake.deliver(&battery(80));
            fake.deliver(&battery(80));
            fake.deliver(&battery(79));
            fake.fail_read(NOT_CONNECTED);
        });
        let mut outside = Scripted::new(&shared, [session, Try::Fails]);
        outside.run();
        assert_eq!(shared.battery.load(Ordering::Acquire), 79);
        // The session starting and ending, and the two changes.
        assert_eq!(outside.posted(WM_APP_STATUS), 4);
        assert!(shared.take_messages().is_empty());
    }

    #[test]
    fn a_wake_from_a_nap_gets_a_heartbeat_at_once() {
        let shared = fake_shared();
        let fake = FakeDial::default();
        let session = Try::Dial(fake.clone(), |fake| {
            // Two beats waiting are one, so the connect's has to go out first.
            fake.wait_until(|sent| sent.contains(&BEAT));
            fake.deliver(&NAP);
            fake.deliver(&WOKE);
            fake.fail_read(NOT_CONNECTED);
        });
        Scripted::new(&shared, [session, Try::Fails]).run();
        // One from the connect, one from the wake. Naps aren't the UI's business.
        assert!(fake.sent().iter().filter(|c| **c == BEAT).count() >= 2);
        assert!(shared.take_messages().is_empty());
    }

    #[test]
    fn a_pause_during_the_connect_still_hands_the_dial_back() {
        let shared = fake_shared();
        let fake = FakeDial::default();
        let mut outside = Scripted::new(&shared, [Try::Dial(fake.clone(), |_| {}), Try::Fails]);
        // The pause comes while the connect is on its way, the resume in the wait.
        outside.during_clear = |shared| shared.paused.store(true, Ordering::Release);
        outside.during_wait = |shared| shared.paused.store(false, Ordering::Release);
        outside.run();
        assert_eq!(fake.sent().last(), Some(&HAND_BACK));
        assert_eq!(shared.session.load(Ordering::Acquire), 1);
        assert_eq!(outside.waits.borrow().first(), Some(&None));
    }

    #[test]
    fn a_suspension_nobody_ended_is_ended_at_the_limit() {
        let shared = fake_shared();
        *shared.suspended.lock().unwrap() = Instant::now().checked_sub(SUSPEND_LIMIT);
        let mut outside = Scripted::new(&shared, fails(1));
        outside.run();
        assert_eq!(outside.posted(WM_APP_AWAKE), 1);
        assert_eq!(shared.suspended_since(), None);
        assert_eq!(outside.waits(), [Duration::ZERO, QUICK_RETRY]);
    }

    #[test]
    fn a_suspension_ended_in_time_says_nothing() {
        let shared = fake_shared();
        shared.suspend();
        let mut outside = Scripted::new(&shared, fails(1));
        outside.during_wait = |shared| shared.wake();
        outside.run();
        assert_eq!(outside.posted(WM_APP_AWAKE), 0);
    }

    fn shared_with_session() -> (Arc<Shared<FakeDial>>, FakeDial, Dial<FakeDial>) {
        let shared = fake_shared();
        let fake = FakeDial::default();
        let dial = Dial::over(fake.clone()).unwrap_or_else(|e| panic!("{e}"));
        *shared.handle.lock().unwrap() = Some(dial.handle());
        (shared, fake, dial)
    }

    fn after_the_beats(fake: &FakeDial) -> Vec<Command> {
        fake.sent().into_iter().skip(1).filter(|c| *c != BEAT).collect()
    }

    #[test]
    fn a_pause_gives_the_knob_its_full_click_and_hands_back() {
        let (shared, fake, _dial) = shared_with_session();
        shared.pause();
        fake.wait_until(|sent| sent.last() == Some(&HAND_BACK));
        assert_eq!(after_the_beats(&fake), [Command::SetMotorStrength(255), HAND_BACK]);
        assert!(shared.away());
        shared.resume();
        assert!(!shared.away());
    }

    #[test]
    fn going_to_sleep_waits_for_the_hand_back_to_reach_the_dial() {
        let (shared, fake, _dial) = shared_with_session();
        shared.suspend();
        assert_eq!(after_the_beats(&fake), [Command::SetMotorStrength(255), HAND_BACK]);
        assert!(shared.away());
        shared.wake();
        assert!(!shared.away());
    }

    #[test]
    fn going_to_sleep_doesnt_wait_for_a_stuck_radio_for_ever() {
        let (shared, fake, _dial) = shared_with_session();
        fake.hold_writes(true);
        shared.suspend();
        let reached = fake.sent().contains(&HAND_BACK);
        // Let go before checking: a failed check would wait on the radio for ever.
        fake.hold_writes(false);
        assert!(!reached);
    }

    #[test]
    fn commands_go_to_the_session_and_with_none_go_nowhere() {
        let (shared, fake, _dial) = shared_with_session();
        shared.send(Command::GetBattery);
        fake.wait_until(|sent| sent.contains(&Command::GetBattery));
        *shared.handle.lock().unwrap() = None;
        shared.send(Command::GetVersion);
        shared.pause();
        assert!(!fake.sent().contains(&Command::GetVersion));
    }

    #[test]
    fn being_stirred_ends_only_a_suspension_old_enough() {
        let shared = fake_shared();
        assert!(!shared.stirred());
        shared.suspend();
        assert!(!shared.stirred());
        assert!(shared.away());
        *shared.suspended.lock().unwrap() = Instant::now().checked_sub(STIRRED_AFTER);
        assert!(shared.stirred());
        assert!(!shared.away());
    }

    #[test]
    fn suspended_waits_end_at_the_limit_and_paused_ones_dont() {
        let shared = fake_shared();
        shared.pause();
        assert_eq!(shared.wait_while_away(), None);
        shared.suspend();
        assert!(shared.wait_while_away().is_some_and(|wait| wait <= SUSPEND_LIMIT));
    }

    #[test]
    fn a_shut_down_hands_back_and_ends_the_thread() {
        let (shared, fake, dial) = shared_with_session();
        shared.shut_down();
        fake.wait_until(|sent| sent.last() == Some(&HAND_BACK));
        drop(dial);
        assert_eq!(fake.sent().iter().filter(|c| **c == HAND_BACK).count(), 1);
        Scripted::new(&shared, []).run();
    }
}
