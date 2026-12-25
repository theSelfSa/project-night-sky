//! Quick Settings' switches beside Wi-Fi and Bluetooth, on a worker of
//! their own: every reading and every switch goes to Windows, which can
//! take a moment. A look (the panel opening, a switch set) is followed by
//! more looks for a while, so the panel follows a change made anywhere
//! while it's up: a switch takes a moment to happen, and the Settings app
//! or a key may change one meanwhile.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nightsky_win::quick::{State, Switches, Toggle};

use crate::log;

/// How often it looks while it's following, and for how long after the last ask.
const EVERY: Duration = Duration::from_millis(1000);
const FOLLOW: Duration = Duration::from_secs(45);

/// What Windows is asked for: a reading, and the switches.
pub(super) trait Backend: Switches {
    fn read(&mut self) -> State;
}

impl Backend for nightsky_win::quick::Windows {
    fn read(&mut self) -> State {
        nightsky_win::quick::Windows::read(self)
    }
}

enum Ask {
    Look,
    Set(Toggle, bool),
}

pub(super) struct QuickHost {
    tx: Sender<Ask>,
    state: Arc<Mutex<State>>,
}

impl QuickHost {
    /// Starts the worker with Windows' own switches; `message` is posted to
    /// `hwnd` when something changed.
    pub(super) fn start(hwnd: isize, message: u32) -> Self {
        Self::with(nightsky_win::quick::Windows::new, move || {
            use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
            // SAFETY: posts to our own window; a closed one only fails.
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd as *mut _)), message, WPARAM(0), LPARAM(0)) };
        })
    }

    /// The worker with any backend, made on its thread (Windows' COM
    /// objects stay on the thread that made them).
    pub(super) fn with<B: Backend + 'static>(make: impl FnOnce() -> B + Send + 'static, changed: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        let _ = std::thread::Builder::new().name("nightsky-quick".into()).spawn(move || worker(make(), rx, &shared, &changed));
        Self { tx, state }
    }

    pub(super) fn state(&self) -> State {
        self.state.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Reads now, and follows for a while.
    pub(super) fn look(&self) {
        let _ = self.tx.send(Ask::Look);
    }

    pub(super) fn set(&self, toggle: Toggle, on: bool) {
        let _ = self.tx.send(Ask::Set(toggle, on));
    }
}

fn worker<B: Backend>(mut backend: B, rx: Receiver<Ask>, state: &Mutex<State>, changed: &dyn Fn()) {
    // Read once at the start, so the first open already has its tiles.
    keep(backend.read(), state, changed);
    let mut until: Option<Instant> = None;
    loop {
        let ask = match until {
            Some(end) if Instant::now() < end => match rx.recv_timeout(EVERY) {
                Ok(ask) => Some(ask),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            },
            _ => match rx.recv() {
                Ok(ask) => Some(ask),
                Err(_) => return,
            },
        };
        if let Some(Ask::Set(toggle, on)) = ask {
            if let Err(why) = backend.set(toggle, on) {
                log::warn(format!("quick settings: {toggle:?} {}: {why}", if on { "on" } else { "off" }));
            }
        }
        if ask.is_some() {
            until = Some(Instant::now() + FOLLOW);
        }
        keep(backend.read(), state, changed);
    }
}

/// What was just read, told to the app when it's news.
fn keep(now: State, state: &Mutex<State>, changed: &dyn Fn()) {
    let mut was = state.lock().unwrap_or_else(|p| p.into_inner());
    if *was != now {
        *was = now;
        drop(was);
        changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightsky_win::quick::Access;
    use std::sync::mpsc::RecvTimeoutError;

    /// Windows as a test has it: what's set is what's read, and every set is
    /// written down. Nothing reaches the PC's own settings.
    struct Fake {
        state: State,
        sets: Arc<Mutex<Vec<(Toggle, bool)>>>,
        refuse: bool,
    }

    impl Switches for Fake {
        fn set(&mut self, toggle: Toggle, on: bool) -> Result<(), String> {
            self.sets.lock().unwrap().push((toggle, on));
            if self.refuse {
                return Err("refused".into());
            }
            match toggle {
                Toggle::Airplane => self.state.airplane = Some(on),
                Toggle::NightLight => self.state.night_light = Some(on),
                Toggle::DoNotDisturb => self.state.dnd = Some(on),
                Toggle::Hotspot => self.state.hotspot = Some(on),
                Toggle::EnergySaver => self.state.saver = Some(on),
                Toggle::Access(a) => {
                    if let Some(x) = self.state.access.iter_mut().find(|(x, _)| *x == a) {
                        x.1 = on;
                    }
                }
            }
            Ok(())
        }
    }

    impl Backend for Fake {
        fn read(&mut self) -> State {
            self.state.clone()
        }
    }

    fn host(refuse: bool) -> (QuickHost, Arc<Mutex<Vec<(Toggle, bool)>>>, Receiver<()>) {
        let sets = Arc::new(Mutex::new(Vec::new()));
        let state = State { airplane: Some(false), night_light: Some(false), dnd: Some(false), hotspot: None, saver: Some(false), access: vec![(Access::Magnifier, false), (Access::StickyKeys, true)] };
        let fake = Fake { state, sets: sets.clone(), refuse };
        let (told, heard) = channel();
        let host = QuickHost::with(move || fake, move || {
            let _ = told.send(());
        });
        (host, sets, heard)
    }

    fn wait(heard: &Receiver<()>) -> Result<(), RecvTimeoutError> {
        heard.recv_timeout(Duration::from_secs(5))
    }

    #[test]
    fn windows_is_read_at_the_start_and_the_app_told() {
        let (host, sets, heard) = host(false);
        // Read before anyone looks, so the first Win+A has its tiles.
        wait(&heard).unwrap();
        let s = host.state();
        assert_eq!((s.airplane, s.night_light, s.hotspot), (Some(false), Some(false), None));
        host.look();
        assert_eq!(heard.recv_timeout(Duration::from_millis(300)), Err(RecvTimeoutError::Timeout), "a look that finds nothing new tells nothing");
        assert!(sets.lock().unwrap().is_empty(), "a look sets nothing");
    }

    #[test]
    fn each_switch_goes_to_windows_and_the_new_state_is_read_back() {
        let (host, sets, heard) = host(false);
        host.look();
        wait(&heard).unwrap();
        for (toggle, on) in [(Toggle::NightLight, true), (Toggle::DoNotDisturb, true), (Toggle::Airplane, true), (Toggle::EnergySaver, true), (Toggle::Access(Access::Magnifier), true), (Toggle::Access(Access::StickyKeys), false)] {
            host.set(toggle, on);
            wait(&heard).unwrap();
            assert_eq!(host.state().get(toggle), Some(on), "{toggle:?}");
        }
        assert_eq!(sets.lock().unwrap().len(), 6, "one set each, nothing else");
    }

    #[test]
    fn a_refused_switch_keeps_what_windows_says() {
        let (host, sets, heard) = host(true);
        host.look();
        wait(&heard).unwrap();
        host.set(Toggle::NightLight, true);
        assert_eq!(heard.recv_timeout(Duration::from_millis(800)), Err(RecvTimeoutError::Timeout), "nothing changed, so the app isn't told");
        assert_eq!(host.state().night_light, Some(false));
        assert_eq!(*sets.lock().unwrap(), [(Toggle::NightLight, true)]);
    }
}
