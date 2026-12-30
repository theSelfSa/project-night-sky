//! What the taskbar shows and switches: Wi-Fi networks, Bluetooth, the battery
//! and notifications. All of it can stall for a moment, so a worker reads it and
//! the app only ever looks at the last answer. By itself it only glances at the
//! network and battery; scanning for Wi-Fi disturbs the connection, so that and
//! the other slow reads wait for a panel to ask.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Devices::Radios::{Radio, RadioKind, RadioState, RadioAccessStatus};
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::NetworkManagement::WiFi::{
    L2_NOTIFICATION_DATA, WLAN_CONNECTION_NOTIFICATION_DATA, WLAN_NOTIFICATION_SOURCE_ACM, WlanReasonCodeToString, WlanRegisterNotification, wlan_notification_acm_connection_attempt_fail,
    wlan_notification_acm_connection_complete, WLAN_AVAILABLE_NETWORK_CONNECTED, WLAN_AVAILABLE_NETWORK_HAS_PROFILE, WLAN_AVAILABLE_NETWORK_LIST, WLAN_CONNECTION_ATTRIBUTES, WLAN_CONNECTION_PARAMETERS, WLAN_INTERFACE_INFO_LIST, WlanCloseHandle,
    WlanConnect, WlanDeleteProfile, WlanDisconnect, WlanEnumInterfaces, WlanFreeMemory, WlanGetAvailableNetworkList, WlanGetProfile, WlanOpenHandle, WlanQueryInterface, WlanScan, WlanSetProfile, dot11_BSS_type_infrastructure,
    wlan_connection_mode_profile, wlan_intf_opcode_current_connection,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{GUID, HSTRING, PCWSTR};

/// A paired Bluetooth device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paired {
    pub name: String,
    pub connected: bool,
    /// It makes sound, so it can be asked to connect or let go.
    pub audio: bool,
}

/// A network in range.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Network {
    pub ssid: String,
    pub quality: u32,
    pub secured: bool,
    /// Windows has its password.
    pub saved: bool,
    pub connected: bool,
    /// The saved profile's own name, which needn't match the network's.
    pub profile: String,
    /// How it's secured, as Windows saw it (DOT11_AUTH_ALGORITHM and
    /// DOT11_CIPHER_ALGORITHM).
    pub auth: u32,
    pub cipher: u32,
}

impl Network {
    /// It signs in with an account, not a password: only Windows' own sign-in
    /// can join it.
    pub fn enterprise(&self) -> bool {
        security(self.auth, self.cipher).is_err()
    }
}

/// A notification waiting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Note {
    pub id: u32,
    pub app: String,
    /// The app's id, to open it as clicking a notification does.
    pub app_id: String,
    pub title: String,
    pub text: String,
    /// Its lines after the text, one after another.
    pub more: String,
    /// When it came (seconds since 1970, UTC), where Windows says.
    pub at: Option<i64>,
}

/// The last reading.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// `None`: this PC has no such radio.
    pub wifi_on: Option<bool>,
    /// The network it's on, and how good the signal is, 0 to 100.
    pub network: Option<(String, u32)>,
    pub networks: Vec<Network>,
    /// Windows won't list them: its Location is off.
    pub location_off: bool,
    pub bluetooth_on: Option<bool>,
    /// Paired devices: name, connected.
    pub paired: Vec<Paired>,
    /// Percent, and whether it's charging. `None`: no battery.
    pub battery: Option<(u8, bool)>,
    /// A cable connection is up.
    pub wired: bool,
    /// Seconds left, when Windows knows.
    pub battery_left: Option<u32>,
    /// `None`: Windows doesn't let this app read them.
    pub notes: Option<Vec<Note>>,
}

enum Ask {
    /// A full look: a panel is opening. `true` scans for networks too.
    Refresh(bool),
    /// The connection changed, by a cable or outside Project Night Sky.
    Changed,
    Set(RadioKind, bool),
    Join(String, Option<String>),
    Leave,
    Dismiss(Option<u32>),
    /// Asks a Bluetooth audio device to connect, or to let go.
    /// Windows gave up on joining this network, and its reason code.
    JoinFailed(String, u32),
}

/// Where Windows' news about a join goes. It arrives on a thread of its own.
static JOIN_NEWS: Mutex<Option<Sender<Ask>>> = Mutex::new(None);
/// Which reader `JOIN_NEWS` is for: the last one started.
static JOIN_FOR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Whether this event says a connection attempt failed.
fn join_failed(code: u32, reason: u32) -> bool {
    let failed = code == wlan_notification_acm_connection_attempt_fail.0 as u32;
    let done = code == wlan_notification_acm_connection_complete.0 as u32;
    failed || (done && reason != 0)
}

unsafe extern "system" fn join_news(data: *mut L2_NOTIFICATION_DATA, _context: *mut std::ffi::c_void) {
    // SAFETY: Windows hands over valid data for the length of this call.
    let Some(data) = (unsafe { data.as_ref() }) else { return };
    if data.NotificationSource != WLAN_NOTIFICATION_SOURCE_ACM || data.pData.is_null() || (data.dwDataSize as usize) < size_of::<WLAN_CONNECTION_NOTIFICATION_DATA>() {
        return;
    }
    // SAFETY: these two codes carry this struct, and its size was just checked.
    let news = unsafe { &*(data.pData as *const WLAN_CONNECTION_NOTIFICATION_DATA) };
    if join_failed(data.NotificationCode, news.wlanReasonCode) {
        let ssid = String::from_utf8_lossy(&news.dot11Ssid.ucSSID[..(news.dot11Ssid.uSSIDLength as usize).min(32)]).to_string();
        if let Some(tx) = JOIN_NEWS.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
            let _ = tx.send(Ask::JoinFailed(ssid, news.wlanReasonCode));
        }
    }
}

/// What to tell you. A password just typed that fails the key exchange is
/// nearly always mistyped.
fn join_message(ssid: &str, typed: bool, reason: u32) -> String {
    const KEY_EXCHANGE_FAILED: u32 = 0x48005;
    if typed && reason == KEY_EXCHANGE_FAILED { format!("Check the password for {ssid}") } else { format!("Couldn't join {ssid}") }
}

/// Windows' words for why a join failed.
fn join_reason(code: u32) -> String {
    let mut text = [0u16; 256];
    // SAFETY: the buffer's length goes with it, and Windows writes through this
    // pointer and ends the text with a zero.
    let done = unsafe { WlanReasonCodeToString(code, std::slice::from_raw_parts(text.as_mut_ptr(), text.len()), None) };
    let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    if done == ERROR_SUCCESS.0 && end > 0 { String::from_utf16_lossy(&text[..end]) } else { format!("Windows reason {code}") }
}

pub struct System {
    tx: Sender<Ask>,
    status: Arc<Mutex<Status>>,
    /// Its number, for `JOIN_FOR`.
    id: u32,
    /// Hears the connection change, until this is dropped.
    _watch: Option<crate::network::Watch>,
}

/// Dropped, it stops: once no one can ask it anything, its worker ends.
impl Drop for System {
    fn drop(&mut self) {
        let mut news = JOIN_NEWS.lock().unwrap_or_else(|p| p.into_inner());
        if JOIN_FOR.load(Ordering::Acquire) == self.id {
            *news = None;
        }
    }
}

/// How often it looks by itself: networks change without telling anyone.
const EVERY: Duration = Duration::from_secs(20);

/// Whether you asked for notifications to be read.
static READ_NOTES: AtomicBool = AtomicBool::new(false);

/// Lets it read notifications, or stops it.
pub fn read_notes(on: bool) {
    READ_NOTES.store(on, Ordering::Release);
}

impl System {
    /// Starts reading; `message` is posted to `hwnd` when something changed.
    pub fn start(hwnd: isize, message: u32) -> Self {
        let (tx, rx) = channel();
        let id = JOIN_FOR.fetch_add(1, Ordering::AcqRel) + 1;
        *JOIN_NEWS.lock().unwrap_or_else(|p| p.into_inner()) = Some(tx.clone());
        let status = Arc::new(Mutex::new(Status::default()));
        let shared = status.clone();
        let news = tx.clone();
        let watch = crate::network::watch(move |_| {
            let _ = news.send(Ask::Changed);
        });
        let _ = std::thread::Builder::new().name("nightsky-system".into()).spawn(move || worker(rx, shared, hwnd, message));
        Self { tx, status, id, _watch: watch }
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Reads everything again; `scan` looks for networks as well.
    pub fn refresh(&self, scan: bool) {
        let _ = self.tx.send(Ask::Refresh(scan));
    }

    pub fn set_wifi(&self, on: bool) {
        let _ = self.tx.send(Ask::Set(RadioKind::WiFi, on));
    }

    pub fn set_bluetooth(&self, on: bool) {
        let _ = self.tx.send(Ask::Set(RadioKind::Bluetooth, on));
    }

    /// Joins a network; a password saves it for next time.
    pub fn join(&self, ssid: String, password: Option<String>) {
        let _ = self.tx.send(Ask::Join(ssid, password));
    }

    pub fn leave(&self) {
        let _ = self.tx.send(Ask::Leave);
    }

    /// Clears one notification, or all of them.
    pub fn dismiss(&self, id: Option<u32>) {
        let _ = self.tx.send(Ask::Dismiss(id));
    }
}

fn radio(kind: RadioKind) -> Option<Radio> {
    let radios = Radio::GetRadiosAsync().ok()?.join().ok()?;
    radios.into_iter().find(|r| r.Kind().is_ok_and(|k| k == kind))
}

/// Whether Bluetooth is on, if there's a radio to ask.
pub fn bluetooth_on() -> Option<bool> {
    radio_on(RadioKind::Bluetooth)
}

fn radio_on(kind: RadioKind) -> Option<bool> {
    radio(kind).and_then(|r| r.State().ok()).map(|s| s == RadioState::On)
}

/// Switches a radio and waits for it: the change is asked for at once but takes
/// a moment to happen, and reading too soon would show the old state.
fn set_radio(kind: RadioKind, on: bool) -> Result<(), String> {
    let radio = radio(kind).ok_or("no such radio")?;
    let access = Radio::RequestAccessAsync().and_then(|a| a.join()).map_err(|e| e.to_string())?;
    if access != RadioAccessStatus::Allowed {
        return Err(format!("access: {}", access.0));
    }
    let done = radio.SetStateAsync(if on { RadioState::On } else { RadioState::Off }).and_then(|a| a.join()).map_err(|e| e.to_string())?;
    if done != RadioAccessStatus::Allowed {
        return Err(format!("refused: {}", done.0));
    }
    for _ in 0..20 {
        if radio_on(kind) == Some(on) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    Err("the radio didn't change".to_string())
}

/// A Native Wifi session, and the machine's first Wi-Fi adapter.
struct Wlan {
    handle: HANDLE,
    guid: GUID,
}

impl Wlan {
    fn open() -> Option<Self> {
        // SAFETY: Native Wifi calls; what Windows allocates is freed here.
        unsafe {
            let (mut version, mut handle) = (0u32, HANDLE::default());
            if WlanOpenHandle(2, None, &mut version, &mut handle) != ERROR_SUCCESS.0 {
                return None;
            }
            let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
            let mut guid = None;
            if WlanEnumInterfaces(handle, None, &mut list) == ERROR_SUCCESS.0 && !list.is_null() {
                if (*list).dwNumberOfItems > 0 {
                    guid = Some((*(*list).InterfaceInfo.as_ptr()).InterfaceGuid);
                }
                WlanFreeMemory(list.cast());
            }
            match guid {
                Some(guid) => Some(Self { handle, guid }),
                None => {
                    WlanCloseHandle(handle, None);
                    None
                }
            }
        }
    }

    fn current(&self) -> Option<(String, u32)> {
        // SAFETY: as above.
        unsafe {
            let (mut size, mut data) = (0u32, std::ptr::null_mut());
            let said = WlanQueryInterface(self.handle, &self.guid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None);
            if said == ERROR_ACCESS_DENIED.0 {
                return crate::network::wifi();
            }
            if said != ERROR_SUCCESS.0 || data.is_null() {
                return None;
            }
            let attributes = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
            let ssid = attributes.wlanAssociationAttributes.dot11Ssid;
            let name = String::from_utf8_lossy(&ssid.ucSSID[..(ssid.uSSIDLength as usize).min(32)]).to_string();
            let quality = attributes.wlanAssociationAttributes.wlanSignalQuality;
            WlanFreeMemory(data);
            (!name.is_empty()).then_some((name, quality))
        }
    }

    /// What's in range, strongest first, one line a network. None when Windows
    /// won't say, with its Location off.
    fn networks(&self, scan: bool) -> Option<Vec<Network>> {
        let mut out: Vec<Network> = Vec::new();
        // SAFETY: as above; the list holds `dwNumberOfItems` entries.
        unsafe {
            if scan {
                let _ = WlanScan(self.handle, &self.guid, None, None, None);
            }
            let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
            let said = WlanGetAvailableNetworkList(self.handle, &self.guid, 0, None, &mut list);
            if said == ERROR_ACCESS_DENIED.0 {
                return None;
            }
            if said != ERROR_SUCCESS.0 || list.is_null() {
                return Some(out);
            }
            let first = (*list).Network.as_ptr();
            for i in 0..(*list).dwNumberOfItems as usize {
                let n = &*first.add(i);
                let ssid = String::from_utf8_lossy(&n.dot11Ssid.ucSSID[..(n.dot11Ssid.uSSIDLength as usize).min(32)]).to_string();
                if ssid.is_empty() {
                    continue;
                }
                let profile = &n.strProfileName;
                let found = Network {
                    profile: String::from_utf16_lossy(&profile[..profile.iter().position(|c| *c == 0).unwrap_or(profile.len())]),
                    ssid,
                    quality: n.wlanSignalQuality,
                    secured: n.bSecurityEnabled.as_bool(),
                    saved: n.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0,
                    connected: n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
                    auth: n.dot11DefaultAuthAlgorithm.0 as u32,
                    cipher: n.dot11DefaultCipherAlgorithm.0 as u32,
                };
                match out.iter_mut().find(|o| o.ssid == found.ssid) {
                    Some(o) => {
                        o.quality = o.quality.max(found.quality);
                        o.saved |= found.saved;
                        o.connected |= found.connected;
                        if o.profile.is_empty() {
                            o.profile = found.profile;
                        }
                    }
                    None => out.push(found),
                }
            }
            WlanFreeMemory(list.cast());
        }
        out.sort_by_key(|n| (!n.connected, !n.saved, std::cmp::Reverse(n.quality)));
        Some(out)
    }

    /// Hears about joins for as long as this handle is open.
    fn listen(&self) {
        // SAFETY: the callback only reads what it's given and sends it on.
        unsafe { WlanRegisterNotification(self.handle, WLAN_NOTIFICATION_SOURCE_ACM, false, Some(join_news), None, None, None) };
    }

    /// Asks Windows to join; whether it worked comes later, on the network list.
    /// Says what to put back if it doesn't work.
    fn connect(&self, ssid: &str, password: Option<&str>) -> Result<Profile, String> {
        let known = self.networks(false).unwrap_or_default().into_iter().find(|n| n.ssid == ssid);
        // An account sign-in is Windows' own to ask for: its list opens for it.
        if known.as_ref().is_some_and(|n| n.enterprise() && n.profile.is_empty()) {
            crate::shell::open("ms-availablenetworks:");
            return Err("it signs in with an account: Windows' Wi-Fi list is open for it".to_string());
        }
        let saved = profile_to_use(known.as_ref(), password.is_some())?;
        let (auth, cipher) = known.as_ref().map_or((7, 4), |n| (n.auth, n.cipher));
        let existing = known.as_ref().filter(|n| !n.profile.is_empty()).map(|n| n.profile.clone());
        let made = match (&saved, existing) {
            (Some(_), _) => Profile::Kept,
            // A typed password replaces what's saved, so that's read first.
            (None, Some(name)) => self.profile(&name).map_or(Profile::Kept, Profile::Replaced),
            (None, None) => Profile::New,
        };
        let name = match saved {
            Some(saved) => saved,
            None => {
                let xml = HSTRING::from(profile_xml(ssid, password, auth, cipher)?);
                let mut reason = 0u32;
                // SAFETY: as above; the string outlives the call.
                let done = unsafe { WlanSetProfile(self.handle, &self.guid, 0, &xml, None, true, None, &mut reason) };
                if done != ERROR_SUCCESS.0 {
                    return Err(format!("profile refused: {done}, reason {reason}"));
                }
                ssid.to_string()
            }
        };
        let profile = HSTRING::from(name);
        let parameters = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(profile.as_ptr()),
            dot11BssType: dot11_BSS_type_infrastructure,
            ..Default::default()
        };
        // SAFETY: as above; the strings outlive the call.
        let done = unsafe { WlanConnect(self.handle, &self.guid, &parameters, None) };
        if done == ERROR_SUCCESS.0 { Ok(made) } else { Err(format!("connect refused: {done}")) }
    }

    /// A saved profile as Windows would take it back, its key still protected.
    fn profile(&self, name: &str) -> Option<String> {
        let mut xml = windows::core::PWSTR::null();
        // SAFETY: as above; Windows allocates the text, which is freed here.
        unsafe {
            if WlanGetProfile(self.handle, &self.guid, &HSTRING::from(name), None, &mut xml, None, None) != ERROR_SUCCESS.0 {
                return None;
            }
            let text = xml.to_string().ok();
            WlanFreeMemory(xml.0.cast());
            text
        }
    }

    /// A join that failed leaves things as they were.
    fn undo(&self, ssid: &str, made: &Profile) {
        match made {
            Profile::Kept => {}
            Profile::New => self.forget(ssid),
            Profile::Replaced(xml) => {
                let mut reason = 0u32;
                // SAFETY: as above; the string outlives the call.
                unsafe { WlanSetProfile(self.handle, &self.guid, 0, &HSTRING::from(xml), None, true, None, &mut reason) };
            }
        }
    }

    /// Removes a profile that didn't work.
    fn forget(&self, ssid: &str) {
        // SAFETY: as above; the string outlives the call.
        unsafe { WlanDeleteProfile(self.handle, &self.guid, &HSTRING::from(ssid), None) };
    }

    fn disconnect(&self) {
        // SAFETY: as above.
        unsafe { WlanDisconnect(self.handle, &self.guid, None) };
    }
}

impl Drop for Wlan {
    fn drop(&mut self) {
        // SAFETY: the handle we opened.
        unsafe { WlanCloseHandle(self.handle, None) };
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// A saved network, as Windows wants it written: WPA2 with a password.
/// The saved profile to join with, or `None` to make one: for a password just
/// typed, or an open network. A locked network with neither can't be joined.
/// What joining did to Windows' saved networks.
enum Profile {
    Kept,
    New,
    /// A typed password replaced this one.
    Replaced(String),
}

fn profile_to_use(known: Option<&Network>, typed: bool) -> Result<Option<String>, String> {
    match known {
        _ if typed => Ok(None),
        None => Err("it isn't in range".to_string()),
        Some(n) if !n.profile.is_empty() => Ok(Some(n.profile.clone())),
        Some(n) if n.secured => Err("it needs a password".to_string()),
        Some(_) => Ok(None),
    }
}

/// A network's security in a profile's words, from what Windows saw of it:
/// (authentication, encryption, key type). An error: it signs in with an
/// account, which a profile with a password can't do.
/// https://learn.microsoft.com/en-us/windows/win32/nativewifi/wlan-profileschema-authentication-authencryption-element
fn security(auth: u32, cipher: u32) -> Result<(&'static str, &'static str, &'static str), String> {
    let authentication = match auth {
        1 => "open",
        2 => "shared",
        4 => "WPAPSK",
        7 => "WPA2PSK",
        9 => "WPA3SAE",
        10 => "OWE",
        // WPA, WPA2 and WPA3 enterprise.
        3 | 6 | 8 | 11 => return Err("it signs in with an account".to_string()),
        _ => "WPA2PSK",
    };
    let encryption = match cipher {
        0 => "none",
        1 | 5 | 0x101 => "WEP",
        2 => "TKIP",
        8 => "GCMP",
        9 => "GCMP256",
        _ => "AES",
    };
    Ok((authentication, encryption, if encryption == "WEP" { "networkKey" } else { "passPhrase" }))
}

fn profile_xml(ssid: &str, password: Option<&str>, auth: u32, cipher: u32) -> Result<String, String> {
    let name = escape(ssid);
    let security = match password {
        Some(password) => {
            let (authentication, encryption, key) = security(auth, cipher)?;
            format!(
                "<authEncryption><authentication>{authentication}</authentication><encryption>{encryption}</encryption><useOneX>false</useOneX></authEncryption><sharedKey><keyType>{key}</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>",
                escape(password)
            )
        }
        None if auth == 10 => "<authEncryption><authentication>OWE</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption>".to_string(),
        None => "<authEncryption><authentication>open</authentication><encryption>none</encryption><useOneX>false</useOneX></authEncryption>".to_string(),
    };
    Ok(format!(
        "<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{name}</name><SSIDConfig><SSID><name>{name}</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>auto</connectionMode><MSM><security>{security}</security></MSM></WLANProfile>"
    ))
}

/// Everything paired, classic and low energy (the dial is low energy), with
/// what's connected first. A device of both kinds is one line.
fn paired() -> Vec<Paired> {
    let read = |selector: windows::core::Result<HSTRING>, status: &dyn Fn(&HSTRING) -> windows::core::Result<BluetoothConnectionStatus>| -> windows::core::Result<Vec<(String, bool)>> {
        let mut out = Vec::new();
        for info in DeviceInformation::FindAllAsyncAqsFilter(&selector?)?.join()? {
            let connected = status(&info.Id()?).is_ok_and(|s| s == BluetoothConnectionStatus::Connected);
            out.push((info.Name()?.to_string(), connected));
        }
        Ok(out)
    };
    let classic = read(BluetoothDevice::GetDeviceSelectorFromPairingState(true), &|id| BluetoothDevice::FromIdAsync(id)?.join()?.ConnectionStatus());
    let low_energy = read(BluetoothLEDevice::GetDeviceSelectorFromPairingState(true), &|id| BluetoothLEDevice::FromIdAsync(id)?.join()?.ConnectionStatus());
    let audio = crate::bt_audio::list().unwrap_or_default();
    labelled(merged(classic.into_iter().chain(low_energy).flatten()), &audio)
}

/// Marks what makes sound. One device can show under several names, so they
/// become one line, and a device that makes sound counts as connected only when
/// it can play: earbuds can hold a link without any sound on it.
fn labelled(found: Vec<(String, bool)>, audio: &[crate::bt_audio::BtAudio]) -> Vec<Paired> {
    let named = found.into_iter().map(|(name, connected)| match audio.iter().find(|a| crate::bt_audio::same(&a.name, &name)) {
        Some(sound) => (sound.name.clone(), sound.connected),
        None => (name, connected),
    });
    let mut list: Vec<Paired> = merged(named).into_iter().map(|(name, connected)| Paired { audio: audio.iter().any(|a| a.name == name), connected, name }).collect();
    list.sort_by_key(|p| !p.connected);
    list
}

fn merged(found: impl Iterator<Item = (String, bool)>) -> Vec<(String, bool)> {
    let mut list: Vec<(String, bool)> = Vec::new();
    for (name, connected) in found {
        match list.iter_mut().find(|(known, _)| *known == name) {
            Some((_, was)) => *was |= connected,
            None => list.push((name, connected)),
        }
    }
    list.sort_by(|a, b| (!a.1, &a.0).cmp(&(!b.1, &b.0)));
    list
}

/// The toasts waiting, for incoming calls (calls.rs): `None` without the
/// listener's access.
pub(crate) fn toasts() -> Option<Vec<Note>> {
    notes()
}

fn notes() -> Option<Vec<Note>> {
    let listener = UserNotificationListener::Current().ok()?;
    if listener.RequestAccessAsync().ok()?.join().ok()? != UserNotificationListenerAccessStatus::Allowed {
        return None;
    }
    let found = listener.GetNotificationsAsync(NotificationKinds::Toast).ok()?.join().ok()?;
    let binding = KnownNotificationBindings::ToastGeneric().ok()?;
    let mut out = Vec::new();
    for n in found {
        let id = n.Id().unwrap_or(0);
        let info = n.AppInfo().ok();
        let app = info.as_ref().and_then(|a| a.DisplayInfo().ok()).and_then(|d| d.DisplayName().ok()).map(|s| s.to_string()).unwrap_or_default();
        let app_id = info.as_ref().and_then(|a| a.AppUserModelId().ok()).map(|s| s.to_string()).unwrap_or_default();
        let lines: Vec<String> = n
            .Notification()
            .and_then(|t| t.Visual())
            .and_then(|v| v.GetBinding(&binding))
            .and_then(|b| b.GetTextElements())
            .map(|t| t.into_iter().filter_map(|e| e.Text().ok()).map(|s| s.to_string()).collect())
            .unwrap_or_default();
        // Windows' time: 100 ns ticks since 1601.
        let at = n.CreationTime().ok().map(|t| t.UniversalTime / 10_000_000 - 11_644_473_600).filter(|s| *s > 0);
        let more = lines.iter().skip(2).map(String::as_str).collect::<Vec<_>>().join(" ");
        out.push(Note { id, app, app_id, title: lines.first().cloned().unwrap_or_default(), text: lines.get(1).cloned().unwrap_or_default(), more, at });
    }
    out.reverse();
    Some(out)
}

fn battery() -> (Option<(u8, bool)>, Option<u32>) {
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: fills a local struct.
    if unsafe { GetSystemPowerStatus(&mut s) }.is_err() || s.BatteryFlag == 128 || s.BatteryFlag == 255 || s.BatteryLifePercent > 100 {
        return (None, None);
    }
    // Charging is its own flag: plugged in with a full or held battery isn't.
    const CHARGING: u8 = 8;
    (Some((s.BatteryLifePercent, s.BatteryFlag & CHARGING != 0)), (s.BatteryLifeTime != u32::MAX).then_some(s.BatteryLifeTime))
}

/// Whether a cable connection is up: an Ethernet adapter that's up and has a
/// way out (a gateway).
fn wired() -> bool {
    use windows::Win32::NetworkManagement::IpHelper::{GAA_FLAG_INCLUDE_GATEWAYS, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH};
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::AF_UNSPEC;
    const ETHERNET: u32 = 6;
    // Aligned for the structs it holds.
    let mut buf = vec![0u64; 4096];
    let mut size = (buf.len() * 8) as u32;
    // SAFETY: Windows fills at most `size` bytes; the list is read in place.
    unsafe {
        if GetAdaptersAddresses(AF_UNSPEC.0 as u32, GAA_FLAG_INCLUDE_GATEWAYS, None, Some(buf.as_mut_ptr().cast()), &mut size) != 0 {
            buf = vec![0u64; size as usize / 8 + 1];
            if GetAdaptersAddresses(AF_UNSPEC.0 as u32, GAA_FLAG_INCLUDE_GATEWAYS, None, Some(buf.as_mut_ptr().cast()), &mut size) != 0 {
                return false;
            }
        }
        let mut at = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !at.is_null() {
            let adapter = &*at;
            if adapter.IfType == ETHERNET && adapter.OperStatus == IfOperStatusUp && !adapter.FirstGatewayAddress.is_null() {
                return true;
            }
            at = adapter.Next;
        }
    }
    false
}

/// Everything, for a panel.
fn read(scan: bool) -> Status {
    let wifi_on = radio_on(RadioKind::WiFi);
    let wlan = (wifi_on == Some(true)).then(Wlan::open).flatten();
    let bluetooth_on = radio_on(RadioKind::Bluetooth);
    let (battery, battery_left) = battery();
    let networks = wlan.as_ref().map(|w| w.networks(scan));
    Status {
        wifi_on,
        network: wlan.as_ref().and_then(Wlan::current),
        location_off: networks == Some(None),
        networks: networks.flatten().unwrap_or_default(),
        bluetooth_on,
        paired: if bluetooth_on == Some(true) { paired() } else { Vec::new() },
        battery,
        wired: wired(),
        battery_left,
        notes: if READ_NOTES.load(Ordering::Acquire) { notes() } else { None },
    }
}

/// A glance, for the bar: what's on it, and nothing slow. `kept` is the handle
/// between glances. No answer can mean it went bad, so that lets it go too.
fn glance(last: &Status, kept: &mut Option<Wlan>) -> Status {
    let (battery, battery_left) = battery();
    let network = (last.wifi_on == Some(true)).then(|| kept.take().or_else(Wlan::open)).flatten().and_then(|wlan| {
        let network = wlan.current()?;
        *kept = Some(wlan);
        Some(network)
    });
    Status { network, battery, battery_left, ..last.clone() }
}

/// What didn't go through: what to tell you, and the reason for the log.
static FAILED: Mutex<Option<(String, String)>> = Mutex::new(None);

fn fail(say: impl Into<String>, why: impl std::fmt::Display) {
    *FAILED.lock().unwrap_or_else(|p| p.into_inner()) = Some((say.into(), why.to_string()));
}

/// What went wrong with a radio, a network or notifications, once: what to
/// tell you and the reason.
pub fn take_failure() -> Option<(String, String)> {
    FAILED.lock().unwrap_or_else(|p| p.into_inner()).take()
}

/// Windows gives a Wi-Fi scan this long to finish.
const SETTLE: Duration = Duration::from_secs(4);
/// How long a join gets before it counts as failed, if Windows never says.
const JOIN_LIMIT: Duration = Duration::from_secs(20);

fn worker(rx: Receiver<Ask>, status: Arc<Mutex<Status>>, hwnd: isize, message: u32) {
    // SAFETY: COM for this thread; it only reads and sets these things.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let mut settle = false;
    let mut first = true;
    // The network being joined, what that did to its profile, since when, and
    // the handle that hears about it.
    let mut joining: Option<(String, Profile, Instant, Wlan)> = None;
    let mut kept_wlan = None;
    loop {
        // What the next reading has to be.
        let mut full = None;
        match rx.recv_timeout(if first { Duration::ZERO } else if settle { SETTLE } else { EVERY }) {
            Ok(Ask::Set(kind, on)) => {
                if let Err(why) = set_radio(kind, on) {
                    fail(format!("Couldn't switch {}", if kind == RadioKind::WiFi { "Wi-Fi" } else { "Bluetooth" }), why);
                }
                full = Some(true);
            }
            Ok(Ask::Join(ssid, password)) => {
                if let Some(wlan) = Wlan::open() {
                    wlan.listen();
                    match wlan.connect(&ssid, password.as_deref()) {
                        Ok(made) => joining = Some((ssid, made, Instant::now(), wlan)),
                        Err(why) => fail(format!("Couldn't join {ssid}"), why),
                    }
                }
                settle = true;
                full = Some(false);
            }
            Ok(Ask::JoinFailed(ssid, reason)) => {
                if joining.as_ref().is_some_and(|j| j.0 == ssid) {
                    if let Some((ssid, made, _, wlan)) = joining.take() {
                        fail(join_message(&ssid, !matches!(made, Profile::Kept), reason), join_reason(reason));
                        // A wrong password shouldn't stay behind as a saved network.
                        wlan.undo(&ssid, &made);
                    }
                    settle = true;
                }
                full = Some(false);
            }
            Ok(Ask::Leave) => {
                if let Some(wlan) = Wlan::open() {
                    wlan.disconnect();
                }
                settle = true;
                full = Some(false);
            }
            Ok(Ask::Dismiss(id)) => {
                let done = UserNotificationListener::Current().and_then(|listener| match id {
                    Some(id) => listener.RemoveNotification(id),
                    // One by one first: the clear-all call alone can quietly do
                    // nothing for an app that isn't packaged.
                    None => {
                        for note in notes().unwrap_or_default() {
                            listener.RemoveNotification(note.id)?;
                        }
                        listener.ClearNotifications()
                    }
                });
                if let Err(e) = done {
                    fail("Couldn't clear notifications", e);
                }
                full = Some(false);
            }
            Ok(Ask::Refresh(scan)) => full = Some(scan),
            // Windows says it several times over: one full look once it's quiet.
            Ok(Ask::Changed) => {
                settle = true;
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if first || settle {
                    full = Some(false);
                }
                settle = false;
            }
            Err(_) => return,
        }
        // A scan answers later, and a change takes a moment: look again then.
        settle |= full == Some(true);
        let now = match full {
            Some(scan) => read(scan),
            None => {
                let last = status.lock().unwrap_or_else(|p| p.into_inner()).clone();
                glance(&last, &mut kept_wlan)
            }
        };
        first = false;
        if let Some((ssid, made, since, wlan)) = &joining {
            if now.networks.iter().any(|n| n.connected && n.ssid == *ssid) {
                joining = None;
            } else if since.elapsed() < JOIN_LIMIT {
                settle = true;
            } else {
                fail(format!("Couldn't join {ssid}"), "it never connected");
                // A wrong password shouldn't stay behind as a saved network.
                wlan.undo(ssid, made);
                settle = !matches!(made, Profile::Kept);
                joining = None;
            }
        }
        let failing = FAILED.lock().unwrap_or_else(|p| p.into_inner()).is_some();
        let mut last = status.lock().unwrap_or_else(|p| p.into_inner());
        if *last != now || failing {
            *last = now;
            // SAFETY: posts to our own window; a stale handle only fails.
            let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), message, WPARAM(0), LPARAM(0)) };
        }
    }
}

/// Windows lets anything be see-through now: its "Transparency effects" switch
/// is on, and battery saver, which turns them off, isn't.
pub fn see_through() -> bool {
    transparency_on() && !crate::power::saver_on()
}

/// Windows' "Transparency effects" switch.
pub fn transparency_on() -> bool {
    crate::registry::dword("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", "EnableTransparency") != Some(0)
}

/// The accent colour chosen in Windows, as 0xRRGGBB.
pub fn accent_colour() -> Option<u32> {
    // Kept the other way round: 0xAABBGGRR.
    let c = crate::registry::dword("Software\\Microsoft\\Windows\\DWM", "AccentColor")?;
    Some((c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16) & 0xFF)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_failed_key_exchange_on_a_typed_password_says_so() {
        assert_eq!(join_message("Home", true, 294917), "Check the password for Home");
        assert_eq!(join_message("Home", false, 294917), "Couldn't join Home");
        assert_eq!(join_message("Home", true, 229), "Couldn't join Home");
    }

    #[test]
    fn only_a_failed_attempt_counts_as_a_failed_join() {
        let (attempt, complete) = (wlan_notification_acm_connection_attempt_fail.0 as u32, wlan_notification_acm_connection_complete.0 as u32);
        assert!(join_failed(attempt, 0));
        assert!(join_failed(complete, 229));
        assert!(!join_failed(complete, 0));
        assert!(!join_failed(21, 229));
    }

    /// Measures a wrong password on a network that isn't saved, then goes back.
    /// `cargo test --release -p nightsky-win join_probe -- --ignored --nocapture`
    /// with NIGHTSKY_JOIN_PROBE set to the network.
    /// What this PC's status reads as, without its notifications (reading those
    /// asks Windows for access).
    #[test]
    #[ignore = "reads this PC's networks, battery and adapters"]
    fn status_probe() {
        let wlan = Wlan::open();
        for n in wlan.as_ref().and_then(|w| w.networks(false)).unwrap_or_default().iter().take(8) {
            println!("{:<24} auth {:>2} cipher {:>3} secured {} saved {} connected {} -> {:?}", n.ssid, n.auth, n.cipher, n.secured, n.saved, n.connected, security(n.auth, n.cipher).map(|s| s.0));
        }
        println!("battery {:?}, wired {}", battery(), wired());
    }

    #[test]
    #[ignore = "drops the connection for a moment"]
    fn join_probe() {
        let target = std::env::var("NIGHTSKY_JOIN_PROBE").expect("the network to try");
        let (tx, rx) = channel();
        *JOIN_NEWS.lock().unwrap() = Some(tx);
        let wlan = Wlan::open().expect("a Wi-Fi adapter");
        let _ = wlan.networks(true);
        std::thread::sleep(SETTLE);
        let list = wlan.networks(false).unwrap_or_default();
        let back = list.iter().find(|n| n.connected).expect("a connection to go back to").ssid.clone();
        let found = list.iter().find(|n| n.ssid == target).expect("the network in range");
        assert!(found.profile.is_empty(), "it's saved, so this would overwrite it");
        wlan.listen();
        let since = Instant::now();
        let made = wlan.connect(&target, Some("not-the-password-7f3k9q2x")).expect("Windows to try");
        let news = rx.recv_timeout(Duration::from_secs(30));
        println!("answer after {:?}: {:?}", since.elapsed(), news.as_ref().map(|n| match n {
            Ask::JoinFailed(ssid, code) => format!("{ssid}: {code}: {}", join_reason(*code)),
            _ => "something else".to_string(),
        }));
        wlan.undo(&target, &made);
        wlan.connect(&back, None).expect("the way back");
    }

    #[test]
    fn earbuds_with_a_link_but_no_sound_arent_connected_and_stay_one_line() {
        let found = vec![("Dial".to_string(), true), ("Buds - Find My".to_string(), true), ("Buds".to_string(), false)];
        let audio = [crate::bt_audio::tests_device("Buds", false)];
        let list = labelled(found, &audio);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].name.as_str(), list[0].connected, list[0].audio), ("Dial", true, false));
        assert_eq!((list[1].name.as_str(), list[1].connected, list[1].audio), ("Buds", false, true));
    }

    #[test]
    fn a_device_of_both_kinds_is_one_line_and_connected_comes_first() {
        let found = [("Speaker", false), ("Dial", false), ("Dial", true), ("Buds", false)].map(|(name, on)| (name.to_string(), on));
        let list = super::merged(found.into_iter());
        let names: Vec<(&str, bool)> = list.iter().map(|(name, on)| (name.as_str(), *on)).collect();
        assert_eq!(names, [("Dial", true), ("Buds", false), ("Speaker", false)]);
    }

    use super::*;

    #[test]
    fn profiles_escape_what_they_hold() {
        let xml = profile_xml("Tom & Jerry", Some("a<b\"c"), 7, 4).unwrap();
        assert!(xml.contains("<name>Tom &amp; Jerry</name>"));
        assert!(xml.contains("<keyMaterial>a&lt;b&quot;c</keyMaterial>"));
        assert!(!xml.contains("Tom & Jerry"));
    }

    #[test]
    fn a_join_uses_the_saved_profile_and_never_guesses_at_a_locked_network() {
        let network = |profile: &str, secured| Network { profile: profile.to_string(), secured, ..Network::default() };
        assert_eq!(profile_to_use(Some(&network("Home ", true)), false), Ok(Some("Home ".to_string())));
        assert_eq!(profile_to_use(Some(&network("", false)), false), Ok(None));
        assert_eq!(profile_to_use(Some(&network("", true)), true), Ok(None));
        assert!(profile_to_use(Some(&network("", true)), false).is_err());
        assert!(profile_to_use(None, false).is_err());
    }

    #[test]
    fn a_profile_takes_the_networks_own_security() {
        let wpa3 = profile_xml("Home", Some("pw"), 9, 4).unwrap();
        assert!(wpa3.contains("<authentication>WPA3SAE</authentication><encryption>AES</encryption>"));
        let old = profile_xml("Old", Some("pw"), 4, 2).unwrap();
        assert!(old.contains("<authentication>WPAPSK</authentication><encryption>TKIP</encryption>"));
        let wep = profile_xml("Wep", Some("12345"), 1, 0x101).unwrap();
        assert!(wep.contains("<encryption>WEP</encryption>") && wep.contains("<keyType>networkKey</keyType>"));
        assert!(profile_xml("Work", Some("pw"), 6, 4).is_err(), "an account sign-in isn't a password");
        assert!(Network { auth: 6, ..Network::default() }.enterprise());
        assert!(!Network { auth: 7, ..Network::default() }.enterprise());
    }

    #[test]
    fn an_open_network_gets_a_profile_with_no_key() {
        let xml = profile_xml("Cafe", None, 1, 0).unwrap();
        assert!(xml.contains("<authentication>open</authentication>"));
        assert!(!xml.contains("keyMaterial"));
    }
}
