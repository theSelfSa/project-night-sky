//! A timeline of what Windows does with sound outputs: each one coming and going,
//! and each change of default, with whether Project Night Sky did it. Windows tells us, so
//! nothing polls, and with nothing changing it costs nothing.
//!
//! Core Audio calls back on its own threads and mustn't be kept waiting or called
//! back into, so the callback only passes the news on to a thread of its own.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eCapture, eCommunications, eMultimedia,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, STGM_READ};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::core::{PCWSTR, Result, implement};

use crate::alt_tab::now_ms;

/// PKEY_Device_FriendlyName: "Headphones (Its Name)".
const NAME: PROPERTYKEY = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0), pid: 14 };
/// A change of default this soon after Project Night Sky asked for one is Project Night Sky's.
const OWN_MS: u64 = 1500;

/// When Project Night Sky last set the default output.
static OWN_AT: AtomicU64 = AtomicU64::new(0);

/// Project Night Sky is about to change the default output.
pub(crate) fn note_own_change() {
    OWN_AT.store(now_ms(), Ordering::Relaxed);
}

/// Who changed the default, going by when Project Night Sky last did.
fn who(own_at: u64, now: u64) -> &'static str {
    if own_at != 0 && now.saturating_sub(own_at) <= OWN_MS { "Project Night Sky" } else { "not Project Night Sky" }
}

fn state_word(state: u32) -> &'static str {
    match state {
        1 => "ready",
        2 => "disabled",
        4 => "not present",
        8 => "unplugged",
        _ => "unknown",
    }
}

/// Marks a device's name, so a report can leave it out (see [`without_names`]).
fn named(name: &str) -> String {
    format!("\u{2039}{name}\u{203A}")
}

/// A log with each device's name swapped for a number, for pasting elsewhere.
/// The same device keeps its number, so what happened can still be followed.
pub fn without_names(log: &str) -> String {
    let mut seen: Vec<&str> = Vec::new();
    let mut out = String::with_capacity(log.len());
    let mut rest = log;
    while let Some(start) = rest.find('\u{2039}') {
        let Some(len) = rest[start..].find('\u{203A}') else { break };
        out.push_str(&rest[..start]);
        let name = &rest[start + '\u{2039}'.len_utf8()..start + len];
        let number = seen.iter().position(|s| *s == name).unwrap_or_else(|| {
            seen.push(name);
            seen.len() - 1
        });
        out.push_str(&format!("device {}", number + 1));
        rest = &rest[start + len + '\u{203A}'.len_utf8()..];
    }
    out.push_str(rest);
    out
}

/// Words for a device name in the log.
pub fn device(name: &str) -> String {
    named(name)
}

enum News {
    State(String, u32),
    Added(String),
    Removed(String),
    Default(&'static str, Option<String>),
}

#[implement(IMMNotificationClient)]
struct Client {
    tx: Sender<News>,
}

fn id(text: &PCWSTR) -> Option<String> {
    // SAFETY: Core Audio passes a valid string, or none, for the call.
    (!text.is_null()).then(|| unsafe { text.to_string() }.ok()).flatten()
}

impl IMMNotificationClient_Impl for Client_Impl {
    fn OnDeviceStateChanged(&self, device: &PCWSTR, state: DEVICE_STATE) -> Result<()> {
        if let Some(device) = id(device) {
            let _ = self.tx.send(News::State(device, state.0));
        }
        Ok(())
    }
    fn OnDeviceAdded(&self, device: &PCWSTR) -> Result<()> {
        if let Some(device) = id(device) {
            let _ = self.tx.send(News::Added(device));
        }
        Ok(())
    }
    fn OnDeviceRemoved(&self, device: &PCWSTR) -> Result<()> {
        if let Some(device) = id(device) {
            let _ = self.tx.send(News::Removed(device));
        }
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, device: &PCWSTR) -> Result<()> {
        let what = match (flow == eCapture, role) {
            (false, r) if r == eMultimedia => "default output",
            (false, r) if r == eCommunications => "default call output",
            (true, r) if r == eCommunications => "default call microphone",
            _ => return Ok(()),
        };
        let _ = self.tx.send(News::Default(what, id(device)));
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// Keeps the timeline running; dropping it stops it.
pub struct AudioLog {
    devices: IMMDeviceEnumerator,
    client: IMMNotificationClient,
}

impl Drop for AudioLog {
    fn drop(&mut self) {
        // SAFETY: unregisters the client registered in `watch`.
        unsafe {
            let _ = self.devices.UnregisterEndpointNotificationCallback(&self.client);
        }
    }
}

fn name_of(devices: &IMMDeviceEnumerator, device: &str) -> String {
    let id = windows::core::HSTRING::from(device);
    // SAFETY: COM calls on live interfaces; the string is copied, then freed.
    let found = unsafe {
        devices.GetDevice(PCWSTR(id.as_ptr())).and_then(|d| d.OpenPropertyStore(STGM_READ)).and_then(|s| s.GetValue(&NAME)).and_then(|v| PropVariantToStringAlloc(&v)).ok().map(|p| {
            let text = p.to_string().unwrap_or_default();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
            text
        })
    };
    found.unwrap_or_else(|| "an unknown output".to_string())
}

/// Calls `log` from a thread of its own with a line for each change.
pub fn watch(log: impl Fn(String) + Send + 'static) -> Result<AudioLog> {
    let (tx, rx) = channel::<News>();
    // SAFETY: COM calls; the client object is kept by the returned watch.
    let (devices, client) = unsafe {
        let _ = CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let client: IMMNotificationClient = Client { tx }.into();
        devices.RegisterEndpointNotificationCallback(&client)?;
        (devices, client)
    };
    let _ = std::thread::Builder::new().name("nightsky-audio-log".into()).spawn(move || {
        // SAFETY: COM for this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // SAFETY: creates the system's device enumerator on this COM thread.
        let Ok(devices) = (unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) }) else { return };
        for news in rx {
            let line = match news {
                News::State(id, state) => format!("audio: {} {}", named(&name_of(&devices, &id)), state_word(state)),
                News::Added(id) => format!("audio: {} added", named(&name_of(&devices, &id))),
                News::Removed(id) => format!("audio: {} removed", named(&name_of(&devices, &id))),
                News::Default(what, Some(id)) => format!("audio: {what} is {}, by {}", named(&name_of(&devices, &id)), who(OWN_AT.load(Ordering::Relaxed), now_ms())),
                News::Default(what, None) => format!("audio: no {what}"),
            };
            log(line);
        }
    });
    Ok(AudioLog { devices, client })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_of_default_says_who_made_it() {
        assert_eq!(who(1000, 1500), "Project Night Sky");
        assert_eq!(who(1000, 1000 + OWN_MS + 1), "not Project Night Sky");
        assert_eq!(who(0, 1500), "not Project Night Sky", "Project Night Sky hasn't changed it at all");
    }

    #[test]
    fn a_report_keeps_what_happened_and_loses_the_names() {
        let log = format!("audio: {} ready\naudio: {} ready\naudio: link {} down\n", named("Headphones (Robin's AirPods)"), named("Speakers"), named("Headphones (Robin's AirPods)"));
        assert_eq!(without_names(&log), "audio: device 1 ready\naudio: device 2 ready\naudio: link device 1 down\n");
    }

    #[test]
    fn a_log_with_no_names_or_a_broken_one_comes_through() {
        assert_eq!(without_names("nothing here"), "nothing here");
        assert_eq!(without_names("cut off \u{2039}name"), "cut off \u{2039}name");
    }

    #[test]
    fn states_have_plain_words() {
        assert_eq!(state_word(1), "ready");
        assert_eq!(state_word(4), "not present");
        assert_eq!(state_word(99), "unknown");
    }
}
