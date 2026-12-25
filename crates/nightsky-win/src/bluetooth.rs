//! Bluetooth devices connecting and disconnecting, from Windows' device
//! watcher (event driven), with the battery level when the device reports it,
//! kept up to date while it stays connected.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationUpdate, DeviceWatcher};
use windows_collections::IMapView;
use windows_collections::IIterable;
use windows::Foundation::{IReference, TypedEventHandler};
use windows::core::{HSTRING, IInspectable, Interface, Result};

use crate::bt_audio;

/// Windows' battery level property for Bluetooth devices.
const BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";

/// A device's battery level is passed on at most this often: the first
/// change at once, any after it within this gathered into one at its end.
const BATTERY_GAP: Duration = Duration::from_secs(3);

#[derive(Clone, Debug)]
pub struct Change {
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
    /// Only its battery level changed (it stays connected): no news of a
    /// device coming or going.
    pub battery_only: bool,
}

/// Keeps the watchers running; dropping it stops them.
pub struct BluetoothWatch {
    watchers: Vec<DeviceWatcher>,
    /// Stops the thread that passes on a battery level held for its gap.
    stop: Arc<AtomicBool>,
    nudge: Sender<()>,
}

impl Drop for BluetoothWatch {
    fn drop(&mut self) {
        for w in &self.watchers {
            let _ = w.Stop();
        }
        self.stop.store(true, Ordering::Release);
        let _ = self.nudge.send(());
    }
}

fn battery_in(props: &IMapView<HSTRING, IInspectable>) -> Option<u8> {
    let value = props.Lookup(&HSTRING::from(BATTERY)).ok()?;
    value.cast::<IReference<u8>>().ok()?.Value().ok()
}

fn battery_of(info: &DeviceInformation) -> Option<u8> {
    battery_in(&info.Properties().ok()?)
}

/// One entry Windows lists for a device: a device can have several (its
/// classic and its LE side, its call side), each with its own level.
#[derive(Debug)]
struct Entry {
    /// The device's one name ([`bt_audio::plain`]).
    device: String,
    level: Option<u8>,
    /// When its level last changed, in the book's own count.
    changed: u64,
}

/// What's been passed on for a device.
#[derive(Debug, Default)]
struct Sent {
    level: Option<u8>,
    at: Option<Instant>,
    /// A different level is held until the gap is up.
    held: bool,
}

/// The battery levels of the connected devices: one level per device, from
/// the entry whose level changed last; passed on only when that changes,
/// and at most once a [`BATTERY_GAP`].
#[derive(Debug, Default)]
struct Batteries {
    entries: HashMap<String, Entry>,
    sent: HashMap<String, Sent>,
    count: u64,
}

impl Batteries {
    /// An entry came. Connecting (`news`), its level goes out with the
    /// news (returned, and counted as passed on); found at start, it's
    /// only noted, for [`Batteries::enumerated`].
    fn added(&mut self, id: &str, name: &str, level: Option<u8>, news: bool, now: Instant) -> Option<u8> {
        let device = bt_audio::plain(name);
        self.count += 1;
        self.entries.insert(id.to_string(), Entry { device: device.clone(), level, changed: self.count });
        let level = self.level(&device);
        if news {
            self.sent.insert(device, Sent { level, at: Some(now), held: false });
        }
        level
    }

    /// An entry went; a device with none left is forgotten.
    fn removed(&mut self, id: &str) {
        let Some(gone) = self.entries.remove(id) else { return };
        if !self.entries.values().any(|e| e.device == gone.device) {
            self.sent.remove(&gone.device);
        }
    }

    /// An entry's level changed: the device's level to pass on now, if any.
    fn updated(&mut self, id: &str, level: u8, now: Instant) -> Option<(String, u8)> {
        let entry = self.entries.get_mut(id)?;
        if entry.level == Some(level) {
            return None;
        }
        self.count += 1;
        entry.level = Some(level);
        entry.changed = self.count;
        let device = entry.device.clone();
        self.offer(&device, now)
    }

    /// The watchers have found every device connected at start: their
    /// levels, not passed on yet.
    fn enumerated(&mut self, now: Instant) -> Vec<(String, u8)> {
        let mut devices: Vec<String> = self.entries.values().map(|e| e.device.clone()).collect();
        devices.sort();
        devices.dedup();
        devices.iter().filter_map(|d| self.offer(d, now)).collect()
    }

    /// The levels held whose gap is up at `now`.
    fn due(&mut self, now: Instant) -> Vec<(String, u8)> {
        let held: Vec<String> = self.sent.iter().filter(|(_, s)| s.held).map(|(d, _)| d.clone()).collect();
        held.iter().filter_map(|d| self.offer(d, now)).collect()
    }

    /// When the next held level is due.
    fn next_due(&self) -> Option<Instant> {
        self.sent.values().filter(|s| s.held).filter_map(|s| s.at).map(|at| at + BATTERY_GAP).min()
    }

    /// A device's one level: its entry whose level changed last.
    fn level(&self, device: &str) -> Option<u8> {
        self.entries.values().filter(|e| e.device == device && e.level.is_some()).max_by_key(|e| e.changed).and_then(|e| e.level)
    }

    /// The device's level, to pass on now if it's new and its gap is up;
    /// held for the gap's end if it's new but too soon.
    fn offer(&mut self, device: &str, now: Instant) -> Option<(String, u8)> {
        let level = self.level(device)?;
        let sent = self.sent.entry(device.to_string()).or_default();
        if sent.level == Some(level) {
            sent.held = false;
            return None;
        }
        if sent.at.is_some_and(|at| now < at + BATTERY_GAP) {
            sent.held = true;
            return None;
        }
        *sent = Sent { level: Some(level), at: Some(now), held: false };
        Some((device.to_string(), level))
    }
}

fn lock(book: &Mutex<Batteries>) -> std::sync::MutexGuard<'_, Batteries> {
    book.lock().unwrap_or_else(|p| p.into_inner())
}

fn battery_news((name, level): (String, u8)) -> Change {
    Change { name, connected: true, battery: Some(level), battery_only: true }
}

/// Calls `on_change` (on a Windows thread) when a paired device connects or
/// disconnects, and when a connected device's battery level changes.
/// Devices already connected at start are not reported, but their battery
/// levels are.
pub fn watch(on_change: impl Fn(Change) + Send + Sync + 'static) -> Result<BluetoothWatch> {
    let on_change = Arc::new(on_change);
    let book: Arc<Mutex<Batteries>> = Arc::default();
    let (nudge, nudged) = mpsc::channel::<()>();
    let stop = Arc::new(AtomicBool::new(false));
    {
        // Passes on a level held for its gap, when the gap is up.
        let (book, on_change, stop) = (book.clone(), on_change.clone(), stop.clone());
        std::thread::Builder::new()
            .name("nightsky-bt-battery".into())
            .spawn(move || {
                loop {
                    let wait = lock(&book).next_due().map_or(Duration::from_secs(3600), |at| at.saturating_duration_since(Instant::now()));
                    match nudged.recv_timeout(wait) {
                        Err(RecvTimeoutError::Disconnected) => return,
                        _ if stop.load(Ordering::Acquire) => return,
                        Ok(()) => {}
                        Err(RecvTimeoutError::Timeout) => {
                            let due = lock(&book).due(Instant::now());
                            for news in due {
                                on_change(battery_news(news));
                            }
                        }
                    }
                }
            })
            .map_err(|_| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    }
    let mut watchers = Vec::new();
    let selectors = [
        BluetoothDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected)?,
        BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected)?,
    ];
    for selector in selectors {
        let props = IIterable::<HSTRING>::from(vec![HSTRING::from(BATTERY)]);
        let watcher = DeviceInformation::CreateWatcherAqsFilterAndAdditionalProperties(&selector, &props)?;
        let names: Arc<Mutex<HashMap<String, String>>> = Arc::default();
        let ready = Arc::new(Mutex::new(false));
        {
            let (names, ready, on_change, book) = (names.clone(), ready.clone(), on_change.clone(), book.clone());
            watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, info| {
                if let Some(info) = info.as_ref() {
                    let id = info.Id()?.to_string();
                    let name = info.Name()?.to_string();
                    names.lock().unwrap_or_else(|p| p.into_inner()).insert(id.clone(), name.clone());
                    let news = *ready.lock().unwrap_or_else(|p| p.into_inner()) && !name.is_empty();
                    let battery = lock(&book).added(&id, &name, battery_of(info), news, Instant::now());
                    if news {
                        on_change(Change { name, connected: true, battery, battery_only: false });
                    }
                }
                Ok(())
            }))?;
        }
        {
            let (names, on_change, book) = (names.clone(), on_change.clone(), book.clone());
            watcher.Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, update| {
                if let Some(update) = update.as_ref() {
                    let id = update.Id()?.to_string();
                    lock(&book).removed(&id);
                    if let Some(name) = names.lock().unwrap_or_else(|p| p.into_inner()).remove(&id) {
                        if !name.is_empty() {
                            on_change(Change { name, connected: false, battery: None, battery_only: false });
                        }
                    }
                }
                Ok(())
            }))?;
        }
        {
            // A connected device's level changed (it's among what changed).
            let (on_change, book, nudge) = (on_change.clone(), book.clone(), nudge.clone());
            watcher.Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, update| {
                if let Some(update) = update.as_ref() {
                    let Some(level) = battery_in(&update.Properties()?) else { return Ok(()) };
                    let id = update.Id()?.to_string();
                    let news = lock(&book).updated(&id, level, Instant::now());
                    match news {
                        Some(news) => on_change(battery_news(news)),
                        None => {
                            let _ = nudge.send(());
                        }
                    }
                }
                Ok(())
            }))?;
        }
        {
            let (ready, on_change, book) = (ready.clone(), on_change.clone(), book.clone());
            watcher.EnumerationCompleted(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(move |_, _| {
                *ready.lock().unwrap_or_else(|p| p.into_inner()) = true;
                let found = lock(&book).enumerated(Instant::now());
                for news in found {
                    on_change(battery_news(news));
                }
                Ok(())
            }))?;
        }
        watcher.Start()?;
        watchers.push(watcher);
    }
    Ok(BluetoothWatch { watchers, stop, nudge })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    /// A device's two entries (its classic and LE side) are one device: one
    /// level, the one that changed last, never flicking between the two.
    #[test]
    fn two_entries_are_one_device_with_one_level() {
        let t = Instant::now();
        let mut b = Batteries::default();
        assert_eq!(b.added("classic", "Buds Pro", None, true, t), None);
        assert_eq!(b.added("le", "Buds Pro", Some(80), true, at(t, 10)), Some(80), "the LE side's level for the device");
        assert_eq!(b.updated("le", 70, at(t, 4000)), Some(("Buds Pro".into(), 70)));
        // The classic side reports too, later and different: it's the newest.
        assert_eq!(b.updated("classic", 69, at(t, 8000)), Some(("Buds Pro".into(), 69)));
        // An LE event that doesn't change its own level is no news.
        assert_eq!(b.updated("le", 70, at(t, 12000)), None);
        // A call side's name is the same device.
        assert_eq!(b.added("hf", "Buds Pro Hands-Free", Some(69), true, at(t, 13000)), Some(69));
    }

    /// The same level again is no news; a new one goes out at once, the
    /// next within the gap is held and goes out at the gap's end, only
    /// the last of several, and none if it came back to what was passed on.
    #[test]
    fn levels_are_passed_on_once_and_at_most_once_a_gap() {
        let t = Instant::now();
        let mut b = Batteries::default();
        b.added("e", "Headset", Some(90), true, t);
        assert_eq!(b.updated("e", 90, at(t, 100)), None, "the same level");
        assert_eq!(b.updated("e", 89, at(t, 3100)), Some(("Headset".into(), 89)), "a new level, the gap up: at once");
        assert_eq!(b.updated("e", 88, at(t, 3200)), None, "within the gap: held");
        assert_eq!(b.updated("e", 87, at(t, 3300)), None);
        assert_eq!(b.next_due(), Some(at(t, 6100)));
        assert_eq!(b.due(at(t, 6000)), vec![], "not yet");
        assert_eq!(b.due(at(t, 6100)), vec![("Headset".into(), 87)], "the last of them, at the gap's end");
        assert_eq!(b.next_due(), None);
        // Back to what was passed on before the gap's end: nothing to say.
        assert_eq!(b.updated("e", 86, at(t, 6200)), None);
        assert_eq!(b.updated("e", 87, at(t, 6300)), None);
        assert_eq!(b.due(at(t, 9100)), vec![]);
        assert_eq!(b.next_due(), None);
    }

    /// Devices connected at start are noted, and their levels passed on
    /// once the watchers have found them all (once, with two watchers).
    #[test]
    fn levels_found_at_start_go_out_once() {
        let t = Instant::now();
        let mut b = Batteries::default();
        assert_eq!(b.added("a", "Mouse", Some(55), false, t), Some(55));
        b.added("b", "Keyboard", None, false, t);
        assert_eq!(b.enumerated(at(t, 50)), vec![("Mouse".into(), 55)]);
        assert_eq!(b.enumerated(at(t, 60)), vec![], "the other watcher: already passed on");
        b.updated("b", 40, at(t, 100));
        assert_eq!(b.updated("a", 54, at(t, 5000)), Some(("Mouse".into(), 54)));
    }

    /// A device whose entries have all gone is forgotten: connecting again,
    /// its level is news again; an entry still there keeps it.
    #[test]
    fn a_device_gone_is_forgotten() {
        let t = Instant::now();
        let mut b = Batteries::default();
        b.added("classic", "Speaker", Some(60), true, t);
        b.added("le", "Speaker", Some(60), true, t);
        b.removed("classic");
        assert_eq!(b.level("Speaker"), Some(60), "its other entry stays");
        assert_eq!(b.updated("le", 60, at(t, 10)), None);
        b.removed("le");
        assert!(b.sent.is_empty() && b.entries.is_empty());
        assert_eq!(b.updated("le", 50, at(t, 20)), None, "an entry it doesn't know");
        assert_eq!(b.added("le", "Speaker", Some(60), true, at(t, 30)), Some(60));
        b.removed("nothing");
    }
}
