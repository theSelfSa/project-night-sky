//! Screen brightness. A laptop's own screen goes through WMI (the same
//! setting as the Windows brightness slider and the Fn keys); external
//! monitors through DDC/CI (the monitor's own setting, like its menu
//! buttons). Each call can take tens of milliseconds, so changes go to a
//! worker thread and coalesce: turning the knob quickly sends one change, not
//! twenty.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR,
    PHYSICAL_MONITOR, SetMonitorBrightness,
};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, EOAC_NONE,
    RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_FLAG_RETURN_WBEM_COMPLETE, WBEM_INFINITE, WbemLocator,
};
use windows::core::{BOOL, BSTR, PCWSTR, Result, w};

/// What the worker is asked.
enum Change {
    /// Every screen this many points brighter or darker.
    By(i32),
    /// Every screen to this level.
    To(u32),
    /// Read the level again: something else may have changed it.
    Read,
}

pub struct Brightness {
    tx: Sender<Change>,
    /// Last known level 0–100 (None until a screen answered).
    level: Arc<Mutex<Option<u32>>>,
}

impl Brightness {
    pub fn start() -> Self {
        let (tx, rx) = channel();
        let level = Arc::new(Mutex::new(None));
        let shared = level.clone();
        let _ = std::thread::Builder::new().name("nightsky-brightness".into()).spawn(move || worker(rx, shared));
        Self { tx, level }
    }

    /// Moves every screen's brightness by `delta` points.
    pub fn step(&self, delta: i32) {
        // Count it now, so quick turns show where they are heading.
        if let Some(level) = self.level.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
            *level = (*level as i32 + delta).clamp(0, 100) as u32;
        }
        let _ = self.tx.send(Change::By(delta));
    }

    /// Sets every screen to `level`, 0 to 100, as a slider asks.
    pub fn set(&self, level: u32) {
        let level = level.min(100);
        *self.level.lock().unwrap_or_else(|p| p.into_inner()) = Some(level);
        let _ = self.tx.send(Change::To(level));
    }

    /// Reads the level again: the Fn keys or a monitor's own buttons may have
    /// changed it.
    pub fn read_again(&self) {
        let _ = self.tx.send(Change::Read);
    }

    /// The level the screens will have once queued changes land.
    pub fn level(&self) -> Option<u32> {
        *self.level.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// When Project Night Sky itself last changed the brightness: the change Windows then
/// reports is its echo, not a key.
static OURS: Mutex<Option<Instant>> = Mutex::new(None);

fn mark_ours() {
    *OURS.lock().unwrap_or_else(|p| p.into_inner()) = Some(Instant::now());
}

/// Whether Project Night Sky changed the brightness itself within `within`.
pub fn ours_lately(within: Duration) -> bool {
    OURS.lock().unwrap_or_else(|p| p.into_inner()).is_some_and(|at| at.elapsed() < within)
}

/// Tells `tell` the built-in screen's new level, 0 to 100, each time it
/// changes: the brightness keys, Windows' slider, or the power plan. WMI
/// raises the event; the thread waits on it and does nothing in between.
/// False when the screen has no such event (a desktop's monitors).
pub fn watch(tell: impl Fn(u32) + Send + 'static) -> bool {
    let (ready, answer) = channel();
    let started = std::thread::Builder::new().name("nightsky-brightness-watch".into()).spawn(move || {
        // SAFETY: COM for this thread only; WMI is free threaded.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let events = events();
        let _ = ready.send(events.is_ok());
        let Ok(events) = events else { return };
        loop {
            let mut found = [None];
            let mut count = 0;
            // SAFETY: one slot for one object; waits without a timer until one comes.
            if unsafe { events.Next(WBEM_INFINITE, &mut found, &mut count) }.is_err() || count == 0 {
                return;
            }
            if let Some(level) = found[0].take().and_then(|event| read_level(&event, w!("Brightness")).ok()) {
                tell(level);
            }
        }
    });
    // The app is starting, and Windows' own service can hang: it isn't waited for long.
    started.is_ok() && answer.recv_timeout(std::time::Duration::from_secs(2)).unwrap_or(false)
}

/// WMI's brightness events, as they come.
fn events() -> Result<IEnumWbemClassObject> {
    // SAFETY: COM calls on live interfaces on this (initialised) thread.
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let services = locator.ConnectServer(&BSTR::from("ROOT\\WMI"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)?;
        CoSetProxyBlanket(&services, 10, 0, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
        services.ExecNotificationQuery(&BSTR::from("WQL"), &BSTR::from("SELECT * FROM WmiMonitorBrightnessEvent"), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)
    }
}

/// A brightness property, 0 to 100: a uint8 comes back as VT_UI1, widened through i32.
fn read_level(object: &IWbemClassObject, name: PCWSTR) -> Result<u32> {
    let mut value = VARIANT::default();
    // SAFETY: a COM call on a live interface.
    unsafe { object.Get(name, 0, &mut value, None, None)? };
    Ok(i32::try_from(&value).or_else(|_| u32::try_from(&value).map(|v| v as i32))?.clamp(0, 100) as u32)
}

/// The built-in screen's level now, read once (None without one). Reads only.
#[cfg(test)]
fn read_now() -> Option<u32> {
    // SAFETY: COM joined on this thread as it is, if it already is.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    Panel::connect().ok()?.get().ok()
}

fn worker(rx: Receiver<Change>, level: Arc<Mutex<Option<u32>>>) {
    // SAFETY: COM for this thread only; WMI is free threaded.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let panel = Panel::connect().ok();
    let store = |value: Option<u32>| {
        if value.is_some() {
            *level.lock().unwrap_or_else(|p| p.into_inner()) = value;
        }
    };
    // Know the level before the first turn, so the island can show it.
    store(panel.as_ref().and_then(|p| p.get().ok()).or_else(|| external(0)));
    while let Ok(first) = rx.recv() {
        // Gather everything sent while the last change was being written: the
        // last level asked for wins, and steps after it add up.
        std::thread::sleep(Duration::from_millis(30));
        let (mut to, mut by, mut read) = (None, 0i32, false);
        for change in std::iter::once(first).chain(rx.try_iter()) {
            match change {
                Change::To(level) => (to, by) = (Some(level), 0),
                Change::By(delta) => by += delta,
                Change::Read => read = true,
            }
        }
        if to.is_none() && by == 0 {
            if read {
                store(panel.as_ref().and_then(|p| p.get().ok()).or_else(|| external(0)));
            }
            continue;
        }
        mark_ours();
        let own = panel.as_ref().and_then(|p| {
            let target = match to {
                Some(level) => (level as i32 + by).clamp(0, 100) as u32,
                None => (p.get().ok()? as i32 + by).clamp(0, 100) as u32,
            };
            p.set(target).ok().map(|()| target)
        });
        let others = match to {
            Some(level) => external_to((level as i32 + by).clamp(0, 100) as u32),
            None => external(by),
        };
        store(own.or(others));
        // Its echo comes after the write, so the mark is from then.
        mark_ours();
    }
}

/// The built-in screen, through WMI's WmiMonitorBrightness classes.
struct Panel {
    services: IWbemServices,
    /// Instance path of the screen's WmiMonitorBrightnessMethods.
    path: BSTR,
    /// WmiSetBrightness's input parameters, ready to fill.
    input: IWbemClassObject,
}

impl Panel {
    fn connect() -> Result<Self> {
        // SAFETY: COM calls on live interfaces on this (initialised) thread.
        unsafe {
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let services = locator.ConnectServer(&BSTR::from("ROOT\\WMI"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)?;
            CoSetProxyBlanket(
                &services,
                10, // RPC_C_AUTHN_WINNT
                0,  // RPC_C_AUTHZ_NONE
                PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )?;
            let methods = first(&query(&services, "SELECT * FROM WmiMonitorBrightnessMethods WHERE Active=TRUE")?)?;
            let mut value = VARIANT::default();
            methods.Get(w!("__PATH"), 0, &mut value, None, None)?;
            let path = BSTR::try_from(&value)?;
            let mut class = None;
            services.GetObject(&BSTR::from("WmiMonitorBrightnessMethods"), WBEM_FLAG_RETURN_WBEM_COMPLETE, None, Some(&mut class), None)?;
            let class = class.ok_or_else(missing)?;
            let mut signature = None;
            class.GetMethod(w!("WmiSetBrightness"), 0, &mut signature, std::ptr::null_mut())?;
            let input = signature.ok_or_else(missing)?.SpawnInstance(0)?;
            Ok(Self { services, path, input })
        }
    }

    fn get(&self) -> Result<u32> {
        let screen = first(&query(&self.services, "SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active=TRUE")?)?;
        read_level(&screen, w!("CurrentBrightness"))
    }

    fn set(&self, percent: u32) -> Result<()> {
        // SAFETY: COM calls on live interfaces; WMI copies the input values.
        unsafe {
            self.input.Put(w!("Brightness"), 0, &VARIANT::from(percent.min(100) as u8), 0)?;
            // WMI passes uint32 as VT_I4; 0 means "until changed again".
            self.input.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)?;
            self.services.ExecMethod(
                &self.path,
                &BSTR::from("WmiSetBrightness"),
                WBEM_FLAG_RETURN_WBEM_COMPLETE,
                None,
                &self.input,
                None,
                None,
            )
        }
    }
}

fn query(services: &IWbemServices, wql: &str) -> Result<IEnumWbemClassObject> {
    // SAFETY: a COM call on a live interface.
    unsafe {
        services.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from(wql),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
    }
}

fn first(rows: &IEnumWbemClassObject) -> Result<IWbemClassObject> {
    let mut found = [None];
    let mut count = 0;
    // SAFETY: one slot for one object.
    unsafe { rows.Next(WBEM_INFINITE, &mut found, &mut count).ok()? };
    found[0].take().filter(|_| count == 1).ok_or_else(missing)
}

fn missing() -> windows::core::Error {
    windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL)
}

fn monitors() -> Vec<PHYSICAL_MONITOR> {
    unsafe extern "system" fn visit(monitor: HMONITOR, _: HDC, _: *mut RECT, param: LPARAM) -> BOOL {
        // SAFETY: `param` points at the list below for the whole enumeration.
        let list = unsafe { &mut *(param.0 as *mut Vec<PHYSICAL_MONITOR>) };
        let mut count = 0;
        // SAFETY: the array is sized from the count Windows reports.
        unsafe {
            if GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count).is_ok() && count > 0 {
                let mut found = vec![PHYSICAL_MONITOR::default(); count as usize];
                if GetPhysicalMonitorsFromHMONITOR(monitor, &mut found).is_ok() {
                    list.extend(found);
                }
            }
        }
        BOOL(1)
    }
    let mut list = Vec::new();
    // SAFETY: the callback only touches `list`, which outlives the call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(visit), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

/// Moves external monitors by `delta` over DDC/CI (0 only reads); the newest
/// level, or None when no monitor answers.
fn external(delta: i32) -> Option<u32> {
    external_with(|percent| (percent + delta).clamp(0, 100), delta != 0)
}

/// Sets external monitors to `level`, 0 to 100, over DDC/CI.
fn external_to(level: u32) -> Option<u32> {
    external_with(|_| level.min(100) as i32, true)
}

/// Each external monitor to `target(its percent now)`, written when `write`.
fn external_with(target: impl Fn(i32) -> i32, write: bool) -> Option<u32> {
    let list = monitors();
    let mut newest = None;
    for m in &list {
        let (mut min, mut current, mut max) = (0, 0, 0);
        // SAFETY: a physical monitor handle from the enumeration above.
        unsafe {
            if GetMonitorBrightness(m.hPhysicalMonitor, &mut min, &mut current, &mut max) == 0 || max <= min {
                continue;
            }
            let span = (max - min) as f32;
            let percent = ((current - min) as f32 / span * 100.0).round() as i32;
            let target = target(percent);
            if !write {
                newest = Some(target as u32);
                continue;
            }
            let raw = min + (target as f32 / 100.0 * span).round() as u32;
            if SetMonitorBrightness(m.hPhysicalMonitor, raw) != 0 {
                newest = Some(target as u32);
            }
        }
    }
    if !list.is_empty() {
        // SAFETY: handles from GetPhysicalMonitorsFromHMONITOR.
        unsafe {
            let _ = DestroyPhysicalMonitors(&list);
        }
    }
    newest
}

#[cfg(test)]
mod tests {
    /// Reads only: the level, where there's a built-in screen, is 0 to 100.
    /// Nothing is set, so the screen stays as it is.
    #[test]
    fn the_built_in_screen_reads_between_dark_and_full() {
        if let Some(level) = super::read_now() {
            assert!(level <= 100, "{level}");
        }
    }

    #[test]
    fn only_a_change_of_ours_lately_counts_as_ours() {
        super::mark_ours();
        assert!(super::ours_lately(std::time::Duration::from_secs(5)));
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(!super::ours_lately(std::time::Duration::from_millis(1)));
    }
}
