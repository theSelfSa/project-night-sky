//! How busy this PC is, for whoever shows it: one thread with Windows'
//! counters open while anyone asks, sampling as often as the most eager of
//! them wants. And its battery and its devices' batteries, as Project Night Sky is
//! told of them.

use std::collections::BTreeMap;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use nightsky_win::stats::{Load, Stats};

/// The first reading comes this soon.
const FIRST: Duration = Duration::from_millis(250);
/// How many readings of the network are kept.
pub const KEPT: usize = 46;

/// Told each reading; none where the counters can't be opened.
pub type Told = Box<dyn Fn(Option<Load>) + Send>;

struct Listener {
    id: u64,
    every: Duration,
    due: Instant,
    told: Told,
}

#[derive(Default)]
struct Hub {
    next: u64,
    listeners: Vec<Listener>,
    running: bool,
}

static HUB: Mutex<Hub> = Mutex::new(Hub { next: 0, listeners: Vec::new(), running: false });
static CHANGED: Condvar = Condvar::new();

fn hub() -> MutexGuard<'static, Hub> {
    HUB.lock().unwrap_or_else(|p| p.into_inner())
}

/// Readings come while this is held.
pub struct Watching(u64);

#[cfg(test)]
impl Watching {
    /// Held by a test that hands out readings itself.
    pub fn nothing() -> Self {
        Self(u64::MAX)
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        hub().listeners.retain(|l| l.id != self.0);
        CHANGED.notify_all();
    }
}

/// Tells `told` how busy the PC is, `every` so often, from a thread of its
/// own. `told` must not ask for or let go of readings itself.
pub fn watch(every: Duration, told: impl Fn(Option<Load>) + Send + 'static) -> Watching {
    let mut h = hub();
    let id = h.next;
    h.next += 1;
    h.listeners.push(Listener { id, every, due: Instant::now() + FIRST, told: Box::new(told) });
    if !h.running {
        h.running = std::thread::Builder::new().name("nightsky-load".into()).spawn(sample).is_ok();
    }
    CHANGED.notify_all();
    Watching(id)
}

fn sample() {
    let mut stats = Stats::new();
    let mut h = hub();
    loop {
        let Some(due) = h.listeners.iter().map(|l| l.due).min() else {
            // Nobody left: the counters are closed until someone asks again.
            h.running = false;
            return;
        };
        let wait = due.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            h = CHANGED.wait_timeout(h, wait).unwrap_or_else(|p| p.into_inner()).0;
            continue;
        }
        drop(h);
        let load = stats.as_mut().map(Stats::sample);
        h = hub();
        let now = Instant::now();
        for l in h.listeners.iter_mut().filter(|l| l.due <= now) {
            l.due = now + if load.is_some() { l.every } else { Duration::from_secs(3600) };
            (l.told)(load);
        }
    }
}

/// How full the disk Windows is on is, 0 to 100.
pub fn disk_full() -> Option<f32> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::HSTRING;
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\";
    let (mut free, mut all) = (0u64, 0u64);
    // SAFETY: fills locals.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(drive), None, Some(&mut all), Some(&mut free)) }.ok()?;
    (all > 0).then(|| (all - free.min(all)) as f32 / all as f32 * 100.0)
}

/// The battery now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Power {
    pub percent: u8,
    pub charging: bool,
    pub on_charger: bool,
    /// Seconds until it's full, or until it's empty.
    pub left: Option<u64>,
}

pub fn power() -> Option<Power> {
    let c = nightsky_win::power::charge()?;
    let left = if c.on_charger { c.to_full } else { nightsky_win::power::seconds_left() };
    Some(Power { percent: c.percent, charging: c.charging, on_charger: c.on_charger, left })
}

/// What widgets about this PC show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pc {
    pub load: Option<Load>,
    pub disk: Option<f32>,
    /// Bytes a second coming in, the latest last.
    pub down: Vec<f32>,
    /// None without a battery.
    pub power: Option<Power>,
    /// Connected devices that say how charged they are, by name.
    pub devices: BTreeMap<String, u8>,
}

impl Pc {
    pub fn read(&mut self, load: Load) {
        self.load = Some(load);
        self.down.push(load.down as f32);
        if self.down.len() > KEPT {
            self.down.remove(0);
        }
    }

    /// A device connected or went, or its battery changed.
    pub fn device(&mut self, name: &str, connected: bool, battery: Option<u8>) {
        match battery {
            Some(b) if connected => {
                self.devices.insert(name.into(), b.min(100));
            }
            _ if !connected => {
                self.devices.remove(name);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn one_thread_reads_for_everyone_and_ends_with_the_last() {
        let (a, b) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
        let count = |n: &Arc<AtomicU32>| {
            let n = n.clone();
            move |l: Option<Load>| {
                assert!(l.is_some_and(|l| (0.0..=100.0).contains(&l.memory)));
                n.fetch_add(1, Ordering::Relaxed);
            }
        };
        let quick = watch(Duration::from_millis(40), count(&a));
        let slow = watch(Duration::from_secs(60), count(&b));
        let end = Instant::now() + Duration::from_secs(10);
        while a.load(Ordering::Relaxed) < 4 {
            assert!(Instant::now() < end, "no readings");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(b.load(Ordering::Relaxed), 1, "as often as it asked, not as often as the other");
        drop(quick);
        let at = a.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(120));
        assert_eq!(a.load(Ordering::Relaxed), at, "told after it let go");
        drop(slow);
        while hub().running {
            assert!(Instant::now() < end, "the thread stayed");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn devices_come_and_go_and_the_network_is_kept_so_far_back() {
        let mut pc = Pc::default();
        pc.device("Mouse", true, None);
        pc.device("Buds", true, Some(80));
        pc.device("Buds", true, None);
        assert_eq!(pc.devices.get("Buds"), Some(&80), "news without a level keeps the last");
        assert_eq!(pc.devices.len(), 1);
        pc.device("Buds", false, Some(80));
        assert!(pc.devices.is_empty());
        for i in 0..100 {
            pc.read(Load { down: f64::from(i), ..Default::default() });
        }
        assert_eq!((pc.down.len(), pc.down.last()), (KEPT, Some(&99.0)));
        assert!(disk_full().is_some_and(|d| d > 0.0 && d < 100.0));
    }
}
