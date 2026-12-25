//! Bluetooth headphones and speakers. Windows has no plain call to connect a
//! paired device, but its Bluetooth audio driver answers two one-shot requests
//! on the device's sound filter: reconnect and disconnect. They only exist for
//! audio devices, so a keyboard or the dial is never offered either.

use windows::Win32::Media::Audio::{DEVICE_STATE_ACTIVE, DEVICE_STATEMASK_ALL, IDeviceTopology, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eRender};
use windows::Win32::Media::KernelStreaming::{IKsControl, KSIDENTIFIER, KSIDENTIFIER_0, KSIDENTIFIER_0_0, KSPROPERTY_TYPE_GET};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::core::{GUID, PCWSTR, Result};

/// KSPROPSETID_BtAudio.
const BT_AUDIO: GUID = GUID::from_u128(0x7FA06C40_B8F6_4C7E_8556_E8C33A12E54D);
const RECONNECT: u32 = 0;
const DISCONNECT: u32 = 1;
/// PKEY_Device_EnumeratorName.
const BUS: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0), pid: 24 };
/// PKEY_DeviceInterface_FriendlyName: the device's own name.
const DEVICE_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x026E516E_B814_414B_83CD_856D6FEF4822), pid: 2 };

/// A device's one name: Windows lists its call side as "... Hands-Free", earbuds
/// add " - Find My" while they're reachable, and an apostrophe is curly in one
/// place and straight in another.
pub fn plain(name: &str) -> String {
    let name = name.trim();
    let name = [" Hands-Free", " Stereo", " - Find My"].iter().find_map(|end| name.strip_suffix(end)).unwrap_or(name);
    name.replace('\u{2019}', "'").trim().to_string()
}

/// These two names are the same device.
pub fn same(a: &str, b: &str) -> bool {
    plain(a) == plain(b)
}

/// This sound output is that device: outputs read "Headphones (Its Name)".
pub fn is_output(output: &str, device: &str) -> bool {
    output.replace('\u{2019}', "'").contains(&plain(device))
}

/// PKEY_Device_ContainerId: the same for everything that is one physical device.
const CONTAINER: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x8C7ED206_3F8A_4827_B3AB_AE9E1FAEFC6C), pid: 2 };

/// What Windows knows a physical device by, read from one of its outputs.
pub fn container_of(device: &IMMDevice) -> Option<String> {
    // SAFETY: COM calls on live interfaces; the string is copied, then freed.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let value = store.GetValue(&CONTAINER).ok()?;
        PropVariantToStringAlloc(&value).ok().and_then(take).map(|id| id.to_lowercase())
    }
}

/// What Windows found this device on: `USB`, `BTHHFENUM`, or `ROOT` for software.
pub fn bus_of(device: &IMMDevice) -> Option<String> {
    // SAFETY: COM calls on live interfaces; the string is copied, then freed.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let value = store.GetValue(&BUS).ok()?;
        PropVariantToStringAlloc(&value).ok().and_then(take)
    }
}

/// What the sound comes out of now is on ([`bus_of`]).
pub fn output_bus() -> Option<String> {
    // SAFETY: COM calls on live interfaces; the caller's thread has COM.
    let device = unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        devices.GetDefaultAudioEndpoint(eRender, windows::Win32::Media::Audio::eMultimedia).ok()?
    };
    bus_of(&device)
}

/// This output belongs to this device. By container when both are known, which
/// can't confuse "Buds" with "Buds Pro"; by name when they aren't.
pub fn owns(device: &BtAudio, output_name: &str, output_container: Option<&str>) -> bool {
    match (device.container.as_deref(), output_container) {
        (Some(a), Some(b)) => a == b,
        _ => is_output(output_name, &device.name),
    }
}

/// A paired Bluetooth audio device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BtAudio {
    pub name: String,
    pub connected: bool,
    /// What Windows knows it by.
    pub container: Option<String>,
    /// Its sound filters; one device has one for music and one for calls.
    filters: Vec<String>,
}

#[cfg(test)]
pub(crate) fn tests_device(name: &str, connected: bool) -> BtAudio {
    BtAudio { name: name.to_string(), connected, container: None, filters: Vec::new() }
}

fn take(p: windows::core::PWSTR) -> Option<String> {
    // SAFETY: a string Windows allocated for us, copied and then freed.
    unsafe {
        let text = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        text
    }
}

fn devices() -> Result<IMMDeviceEnumerator> {
    // SAFETY: creates the system's device enumerator on a COM thread.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// The Bluetooth sound filter an output sits on, if it sits on one.
fn filter_of(device: &IMMDevice) -> Option<String> {
    // SAFETY: COM calls on live interfaces; strings are copied, then freed.
    unsafe {
        let topology = device.Activate::<IDeviceTopology>(CLSCTX_ALL, None).ok()?;
        for i in 0..topology.GetConnectorCount().ok()? {
            let Ok(connector) = topology.GetConnector(i) else { continue };
            let Some(id) = connector.GetDeviceIdConnectedTo().ok().and_then(take) else { continue };
            if id.to_lowercase().contains("bth") {
                return Some(id);
            }
        }
    }
    None
}

fn name_of(device: &IMMDevice) -> Option<String> {
    // SAFETY: COM calls on live interfaces; the string is copied, then freed.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let value = store.GetValue(&DEVICE_NAME).ok()?;
        PropVariantToStringAlloc(&value).ok().and_then(take)
    }
}

/// Every paired Bluetooth audio device Windows has sound for. Music shows as an
/// output, and calls as a microphone on a filter of its own.
pub fn list() -> Result<Vec<BtAudio>> {
    let enumerator = devices()?;
    let mut out: Vec<BtAudio> = Vec::new();
    // SAFETY: COM calls on live interfaces.
    unsafe {
        for flow in [eRender, eCapture] {
            let endpoints = enumerator.EnumAudioEndpoints(flow, windows::Win32::Media::Audio::DEVICE_STATE(DEVICE_STATEMASK_ALL))?;
            for i in 0..endpoints.GetCount()? {
                let Ok(device) = endpoints.Item(i) else { continue };
                let Some(filter) = filter_of(&device) else { continue };
                let Some(name) = name_of(&device) else { continue };
                // Connected means sound can reach it, which a call side alone doesn't give.
                let on = flow == eRender && device.GetState().is_ok_and(|s| s == DEVICE_STATE_ACTIVE);
                merge(&mut out, plain(&name), on, filter, container_of(&device));
            }
        }
    }
    Ok(out)
}

fn merge(list: &mut Vec<BtAudio>, name: String, on: bool, filter: String, container: Option<String>) {
    match list.iter_mut().find(|d| d.name == name) {
        Some(known) => {
            known.connected |= on;
            known.container = known.container.take().or(container);
            if !known.filters.contains(&filter) {
                known.filters.push(filter);
            }
        }
        None => list.push(BtAudio { name, connected: on, container, filters: vec![filter] }),
    }
}

fn ask(enumerator: &IMMDeviceEnumerator, filter: &str, what: u32) -> Result<()> {
    let id = windows::core::HSTRING::from(filter);
    let property = KSIDENTIFIER { Anonymous: KSIDENTIFIER_0 { Anonymous: KSIDENTIFIER_0_0 { Set: BT_AUDIO, Id: what, Flags: KSPROPERTY_TYPE_GET } } };
    let mut returned = 0;
    // SAFETY: COM calls on live interfaces; the request is a local value and
    // carries no data either way.
    unsafe {
        let control = enumerator.GetDevice(PCWSTR(id.as_ptr()))?.Activate::<IKsControl>(CLSCTX_ALL, None)?;
        control.KsProperty(&property, size_of::<KSIDENTIFIER>() as u32, std::ptr::null_mut(), 0, &mut returned)
    }
}

/// Asks the device with this name to connect, or to let go. Both sides have to be
/// asked: the link stays up on the side left out, and on a real speaker asking one
/// took 10 to 17 s to bring stereo back where asking both took 3 to 5.5 s.
pub fn set_connected(name: &str, connect: bool) -> std::result::Result<(), String> {
    let found = list().map_err(|e| e.to_string())?;
    let device = found.iter().find(|d| same(&d.name, name)).ok_or("it isn't an audio device Windows knows")?;
    let enumerator = devices().map_err(|e| e.to_string())?;
    let what = if connect { RECONNECT } else { DISCONNECT };
    let mut outcome = Err("it has no sound filter".to_string());
    for filter in &device.filters {
        let asked = ask(&enumerator, filter, what).map_err(|e| e.to_string());
        if outcome.is_err() {
            outcome = asked;
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_with_two_filters_is_one_device_on_if_either_is() {
        let mut list = Vec::new();
        merge(&mut list, "Buds".into(), false, "a".into(), None);
        merge(&mut list, "Buds".into(), true, "b".into(), Some("x".into()));
        merge(&mut list, "Buds".into(), false, "a".into(), None);
        merge(&mut list, "Speaker".into(), false, "c".into(), None);
        assert_eq!(list.len(), 2);
        assert!(list[0].connected);
        assert_eq!(list[0].filters, ["a", "b"]);
        assert_eq!(list[0].container.as_deref(), Some("x"));
    }

    #[test]
    fn a_call_side_joins_its_device_without_making_it_connected() {
        let mut list = Vec::new();
        merge(&mut list, plain("Buds"), false, "music".into(), None);
        merge(&mut list, plain("Buds Hands-Free"), false, "calls".into(), None);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].filters, ["music", "calls"]);
        assert!(!list[0].connected);
    }

    #[test]
    fn an_output_belongs_to_its_device_even_when_the_names_overlap() {
        let buds = BtAudio { name: "Buds".into(), container: Some("a".into()), ..Default::default() };
        assert!(owns(&buds, "Headphones (Buds)", Some("a")));
        assert!(!owns(&buds, "Headphones (Buds Pro)", Some("b")), "a name can't tell these apart");
        assert!(owns(&buds, "Headphones (Buds)", None), "by name when the container isn't known");
    }

    #[test]
    fn one_device_goes_by_several_names() {
        assert!(same("Studio H20 Hands-Free", "Studio H20"));
        assert!(same("Robin's AirPods Pro - Find My", "Robin\u{2019}s AirPods Pro"));
        assert!(same("Robin\u{2019}s AirPods Pro", "Robin's AirPods Pro"));
        assert!(!same("Garden Speaker", "Studio H20"));
        assert!(is_output("Headphones (Robin\u{2019}s AirPods Pro)", "Robin's AirPods Pro"));
        assert!(!is_output("Speakers (Realtek(R) Audio)", "Garden Speaker"));
    }

    #[test]
    #[ignore = "reads this machine's devices"]
    fn probe() {
        // SAFETY: COM for this test's thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        for device in list().unwrap() {
            println!("{:?} connected={} filters={}", device.name, device.connected, device.filters.len());
        }
    }
}
