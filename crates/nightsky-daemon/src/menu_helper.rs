//! Keeps Project Night Sky's menu helper (`nightsky-menu.exe`), which reads what's selected
//! in Explorer and Windows' own menu for it. What apps put into that menu can
//! hang or crash it, so nothing here waits: it's asked, and what it says comes
//! later or not at all. One that didn't answer is let go, to finish or end by
//! itself (it may have a copy under way), and another starts.

use std::io::BufReader;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use nightsky_ipc::menu::{Ask, Say};

use crate::log;

/// After this many ends within [`TROUBLE`], it isn't started until the oldest
/// of them is past it.
const ENDS: usize = 3;
const TROUBLE: Duration = Duration::from_secs(600);
/// With none running, another is tried after this.
const SOON: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub enum Heard {
    Said(Say),
    /// It ended, or couldn't be started: nothing asked of it is answered.
    Lost,
}

enum Tell {
    Ask(Ask),
    /// Start it, and have it read a menu so the next is quick, this long from now.
    Warm(Duration),
    /// It didn't answer in time.
    Replace,
    Ended(u32),
}

#[derive(Clone)]
pub struct Helper {
    tx: Sender<Tell>,
    pid: Arc<AtomicU32>,
}

impl Helper {
    /// The helper beside this program.
    pub fn exe() -> Option<PathBuf> {
        let p = std::env::current_exe().ok()?.parent()?.join("nightsky-menu.exe");
        p.is_file().then_some(p)
    }

    /// It starts with the first thing asked of it.
    pub fn new(exe: PathBuf, hear: impl Fn(Heard) + Send + Sync + 'static) -> Option<Self> {
        let (tx, rx) = channel();
        let pid = Arc::new(AtomicU32::new(0));
        let mut keeper = Keeper { exe, tx: tx.clone(), hear: Arc::new(hear), pid: pid.clone(), now: None, last: 0, ends: Vec::new() };
        std::thread::Builder::new().name("nightsky-menu-keeper".into()).spawn(move || keeper.run(rx)).ok()?;
        Some(Self { tx, pid })
    }

    pub fn ask(&self, ask: Ask) {
        let _ = self.tx.send(Tell::Ask(ask));
    }

    pub fn warm(&self, after: Duration) {
        let _ = self.tx.send(Tell::Warm(after));
    }

    pub fn replace(&self) {
        let _ = self.tx.send(Tell::Replace);
    }

    /// Its process, 0 while there's none: what it opens may come to the front.
    pub fn pid(&self) -> u32 {
        self.pid.load(Ordering::Acquire)
    }
}

struct Keeper {
    exe: PathBuf,
    tx: Sender<Tell>,
    hear: Arc<dyn Fn(Heard) + Send + Sync>,
    pid: Arc<AtomicU32>,
    /// The one that's asked: its number, and where it listens.
    now: Option<(Arc<AtomicU32>, u32, ChildStdin)>,
    last: u32,
    ends: Vec<Instant>,
}

/// Whether another may start, after these ends.
fn may_start(ends: &mut Vec<Instant>, now: Instant) -> bool {
    ends.retain(|t| now.saturating_duration_since(*t) < TROUBLE);
    ends.len() < ENDS
}

/// With none running, how long until another is tried: soon, or once the
/// oldest of too many ends is long enough ago.
fn again(ends: &[Instant], now: Instant) -> Duration {
    if ends.len() < ENDS { SOON } else { (ends[ends.len() - ENDS] + TROUBLE).saturating_duration_since(now) + SOON }
}

impl Keeper {
    /// Until whoever asks is gone; then the helper hears the end too, and leaves.
    fn run(&mut self, rx: Receiver<Tell>) {
        let mut warm_at: Option<Instant> = None;
        loop {
            let told = match warm_at {
                Some(at) => rx.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match told {
                Ok(Tell::Ask(ask)) => self.ask(&ask),
                Ok(Tell::Warm(after)) => warm_at = Some(Instant::now() + after),
                Ok(Tell::Replace) => {
                    log::warn("menu helper: no answer in time; starting another");
                    self.let_go();
                    self.ask(&Ask::Warm);
                }
                Ok(Tell::Ended(which)) => {
                    if self.now.as_ref().is_some_and(|(_, n, _)| *n == which) {
                        log::warn("menu helper: it ended by itself");
                        self.let_go();
                        (self.hear)(Heard::Lost);
                        self.ask(&Ask::Warm);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    warm_at = None;
                    if self.now.is_none() {
                        self.ask(&Ask::Warm);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
            // None runs (it wouldn't start, ended too often, or couldn't be
            // written to): tried again in a while, as nobody asks for one
            // that isn't ready.
            if self.now.is_none() && warm_at.is_none() {
                let now = Instant::now();
                warm_at = Some(now + again(&self.ends, now));
            }
        }
    }

    /// The one there is now is on its own: its input closes, which is its word
    /// to leave when it's done.
    fn let_go(&mut self) {
        if let Some((heard, ..)) = self.now.take() {
            heard.store(0, Ordering::Release);
            self.pid.store(0, Ordering::Release);
            self.ends.push(Instant::now());
        }
    }

    fn ask(&mut self, ask: &Ask) {
        if self.now.is_none() && !self.start() {
            // Warming is nothing anyone waits for.
            if *ask != Ask::Warm {
                (self.hear)(Heard::Lost);
            }
            return;
        }
        let Some((_, _, to)) = self.now.as_mut() else { return };
        if ask.write(to).is_err() {
            self.let_go();
            if *ask != Ask::Warm {
                (self.hear)(Heard::Lost);
            }
        }
    }

    fn start(&mut self) -> bool {
        if !may_start(&mut self.ends, Instant::now()) {
            return false;
        }
        let mut command = Command::new(&self.exe);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        // In a folder of Windows' own, so it holds on to no folder of yours.
        command.current_dir(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()));
        let mut child = match nightsky_win::process::spawn_beyond_job(&mut command) {
            Ok(child) => child,
            Err(e) => {
                log::warn(format!("menu helper: couldn't start: {e}"));
                self.ends.push(Instant::now());
                return false;
            }
        };
        let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else { return false };
        self.last = self.last.wrapping_add(1).max(1);
        let which = self.last;
        // Told 0 once it's let go: what it still says is for nobody.
        let heard = Arc::new(AtomicU32::new(which));
        self.pid.store(child.id(), Ordering::Release);
        self.now = Some((heard.clone(), which, to));
        let (hear, tx) = (self.hear.clone(), self.tx.clone());
        let _ = std::thread::Builder::new().name("nightsky-menu-hear".into()).spawn(move || listen(child, BufReader::new(from), &heard, which, &*hear, &tx));
        true
    }
}

fn listen(mut child: Child, mut from: BufReader<std::process::ChildStdout>, heard: &AtomicU32, which: u32, hear: &dyn Fn(Heard), tx: &Sender<Tell>) {
    while let Ok(say) = Say::read(&mut from) {
        if heard.load(Ordering::Acquire) == which {
            hear(Heard::Said(say));
        }
    }
    let _ = tx.send(Tell::Ended(which));
    drop(from);
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_that_keeps_ending_is_left_alone_for_a_while() {
        let t = Instant::now();
        let mut ends = vec![t, t + Duration::from_secs(1)];
        assert!(may_start(&mut ends, t + Duration::from_secs(2)));
        ends.push(t + Duration::from_secs(2));
        assert!(!may_start(&mut ends, t + Duration::from_secs(3)));
        assert!(may_start(&mut ends, t + TROUBLE + Duration::from_secs(1)), "the first two are long ago");
        assert_eq!(ends.len(), 1);
    }

    #[test]
    fn with_none_running_another_is_tried_once_it_may_start() {
        let t = Instant::now();
        let mut ends = vec![t, t + Duration::from_secs(1)];
        assert_eq!(again(&ends, t + Duration::from_secs(2)), SOON);
        ends.push(t + Duration::from_secs(2));
        let at = t + Duration::from_secs(3);
        let wait = again(&ends, at);
        assert!(wait > Duration::from_secs(60), "not straight away: {wait:?}");
        assert!(may_start(&mut ends, at + wait), "and then it may");
    }

    /// Only ever waited out when something is wrong.
    const LONG: Duration = Duration::from_secs(60);

    fn said(rx: &Receiver<Heard>, within: Duration) -> Option<Heard> {
        rx.recv_timeout(within).ok()
    }

    #[test]
    fn a_program_that_answers_nothing_is_given_up_on_and_never_blocks() {
        let (tx, rx) = channel();
        // It ends at once, every time.
        let exe = PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32\\whoami.exe");
        let helper = Helper::new(exe, move |h| {
            let _ = tx.send(h);
        })
        .unwrap();
        let asked = Instant::now();
        helper.ask(Ask::Menu { id: 1 });
        assert!(asked.elapsed() < Duration::from_millis(50));
        // Each answer that it's gone is another time it ended, however long this
        // PC takes over it: by the third it isn't started again.
        assert!(matches!(said(&rx, LONG), Some(Heard::Lost)));
        for id in 2..=4 {
            helper.ask(Ask::Menu { id });
            assert!(matches!(said(&rx, LONG), Some(Heard::Lost)), "ask {id}");
        }
        assert_eq!(helper.pid(), 0);
    }
}
