//! Volume through Core Audio: master, per app (by executable name) and the
//! microphones' mute.
//!
//! Must be used on the thread that created it (COM apartment).

use std::cell::RefCell;
use std::ptr;

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    EDataFlow, ERole, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume,
    DEVICE_STATE_ACTIVE, MMDeviceEnumerator, eCapture, eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantToStringAlloc, PropVariantToUInt32};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ};
use windows::core::{GUID, Interface, PCWSTR, Result};

use crate::focus::exe_of;

pub struct Audio {
    devices: IMMDeviceEnumerator,
    /// The default output's volume, kept because each notch of the knob needs it.
    output: RefCell<Option<IAudioEndpointVolume>>,
}

/// What [`Audio::hush`] muted: heard again when this goes.
#[derive(Default)]
pub struct Hushed(Vec<ISimpleAudioVolume>);

impl Hushed {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Drop for Hushed {
    fn drop(&mut self) {
        for v in &self.0 {
            // SAFETY: a COM call on a live interface.
            let _ = unsafe { v.SetMute(false, ptr::null()) };
        }
    }
}

/// A sound output device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub default: bool,
    pub headphones: bool,
    /// What Windows knows the physical device by.
    pub container: Option<String>,
}

/// A microphone that's connected.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mic {
    pub id: String,
    pub name: String,
    /// The default for calls.
    pub default: bool,
    /// What Windows knows the physical device by.
    pub container: Option<String>,
    /// What Windows found it on.
    pub bus: String,
}

impl Mic {
    pub fn bluetooth(&self) -> bool {
        self.bus.starts_with("BTH")
    }

    /// Something you can speak into, not software posing as a microphone.
    pub fn hardware(&self) -> bool {
        !matches!(self.bus.as_str(), "" | "ROOT" | "SW" | "SWD")
    }
}

/// A program with sound on the default output.
#[derive(Clone, Debug, PartialEq)]
pub struct AppSound {
    pub exe: String,
    pub path: String,
    pub level: f32,
    pub muted: bool,
    /// Sound comes out of it right now.
    pub playing: bool,
}

/// Goes with Project Night Sky's own volume changes, and comes back with their
/// notifications, so the volume watch can tell them from everyone else's.
pub const OWN_CHANGE: GUID = GUID::from_u128(0x4b1f_7a02_63de_49c7_8e15_d2a0_96c3_7f18);
/// The same for a volume key Project Night Sky took from Windows, which the watch shows.
pub const KEY_CHANGE: GUID = GUID::from_u128(0x90c2_11e5_7d3a_4f06_a7c4_3be8_51d6_2c09);

const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
const FORM_FACTOR: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 0 };
/// Windows' sound policy object: what the Sound settings use to change the
/// default device. Not in the SDK headers, but the same since Windows 7.
const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[allow(non_snake_case, dead_code)]
mod policy {
    use std::ffi::c_void;

    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::ERole;
    use windows::core::{HRESULT, PCWSTR};

    // Every slot of the vtable is listed so SetDefaultEndpoint sits where Windows has it.
    #[windows::core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
    pub unsafe trait IPolicyConfig: windows::core::IUnknown {
        fn GetMixFormat(&self, device: PCWSTR, format: *mut *mut c_void) -> HRESULT;
        fn GetDeviceFormat(&self, device: PCWSTR, default: i32, format: *mut *mut c_void) -> HRESULT;
        fn ResetDeviceFormat(&self, device: PCWSTR) -> HRESULT;
        fn SetDeviceFormat(&self, device: PCWSTR, endpoint: *mut c_void, mix: *mut c_void) -> HRESULT;
        fn GetProcessingPeriod(&self, device: PCWSTR, default: i32, period: *mut i64, minimum: *mut i64) -> HRESULT;
        fn SetProcessingPeriod(&self, device: PCWSTR, period: *mut i64) -> HRESULT;
        fn GetShareMode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
        fn SetShareMode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
        fn GetPropertyValue(&self, device: PCWSTR, key: *const PROPERTYKEY, value: *mut c_void) -> HRESULT;
        fn SetPropertyValue(&self, device: PCWSTR, key: *const PROPERTYKEY, value: *mut c_void) -> HRESULT;
        fn SetDefaultEndpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
        fn SetEndpointVisibility(&self, device: PCWSTR, visible: i32) -> HRESULT;
    }

    /// A format Windows allocated, copied and then freed.
    unsafe fn taken(format: *mut c_void) -> Option<Vec<u8>> {
        if format.is_null() {
            return None;
        }
        // SAFETY: (for the caller) a live WAVEFORMATEX, its size in its header.
        unsafe {
            let header = std::slice::from_raw_parts(format as *const u8, 18);
            let extra = u16::from_le_bytes([header[16], header[17]]) as usize;
            let bytes = std::slice::from_raw_parts(format as *const u8, 18 + extra).to_vec();
            windows::Win32::System::Com::CoTaskMemFree(Some(format as *const _));
            Some(bytes)
        }
    }

    /// The format Windows has saved for the device, as its raw bytes.
    pub unsafe fn device_format(policy: &IPolicyConfig, device: PCWSTR) -> Option<Vec<u8>> {
        let mut format = std::ptr::null_mut();
        // SAFETY: (for the caller) a live policy object and device id.
        unsafe { policy.GetDeviceFormat(device, 0, &mut format).ok().ok()?; taken(format) }
    }

    /// The format the sound mixer works in for the device, as its raw bytes.
    pub unsafe fn mix_format(policy: &IPolicyConfig, device: PCWSTR) -> Option<Vec<u8>> {
        let mut format = std::ptr::null_mut();
        // SAFETY: (for the caller) a live policy object and device id.
        unsafe { policy.GetMixFormat(device, &mut format).ok().ok()?; taken(format) }
    }

    /// Saves both, as choosing a format in Windows' Sound settings does.
    pub unsafe fn set_formats(policy: &IPolicyConfig, device: PCWSTR, endpoint: &mut [u8], mix: &mut [u8]) -> HRESULT {
        // SAFETY: (for the caller) a live policy object; Windows only reads these.
        unsafe { policy.SetDeviceFormat(device, endpoint.as_mut_ptr() as *mut c_void, mix.as_mut_ptr() as *mut c_void) }
    }

    /// (The interface's methods stay private to this module.)
    pub unsafe fn set_default(policy: &IPolicyConfig, device: PCWSTR, role: ERole) -> HRESULT {
        // SAFETY: (for the caller) a live policy object and device id.
        unsafe { policy.SetDefaultEndpoint(device, role) }
    }
}
use policy::IPolicyConfig;

/// A device's endpoint id.
unsafe fn id_of(device: &windows::Win32::Media::Audio::IMMDevice) -> Option<String> {
    // SAFETY: (for the caller) a live device; the string is copied, then freed.
    unsafe {
        let p = device.GetId().ok()?;
        let id = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        id
    }
}

/// How one sound output is doing, read without playing anything.
#[derive(Clone, Debug, PartialEq)]
pub struct Health {
    pub id: String,
    pub name: String,
    /// Windows will really open a stream on it, the way every app does.
    pub opens: bool,
    /// What the device runs at, in Hz.
    pub device_hz: u32,
    /// What Windows' sound mixer thinks it runs at.
    pub mixer_hz: u32,
    /// Its own volume, 0 to 1.
    pub volume: f32,
    pub muted: bool,
}

impl Health {
    /// Streams are refused because the mixer's rate is out of date. That's the one
    /// fault Project Night Sky knows how to put right.
    pub fn repairable(&self) -> bool {
        !self.opens && self.device_hz != 0 && self.device_hz != self.mixer_hz
    }
}

fn rate_of(format: &[u8]) -> u32 {
    format.get(4..8).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, as it lies in a format.
const FLOAT: [u8; 16] = [0x03, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71];

/// The format for the mixer to match a device: the same rate and channels, in the
/// 32-bit float every mixer format is. Only the extensible kind Windows saves.
fn mixer_format_for(device: &[u8]) -> Option<Vec<u8>> {
    const EXTENSIBLE: u16 = 0xFFFE;
    if device.len() < 40 || u16::from_le_bytes([device[0], device[1]]) != EXTENSIBLE {
        return None;
    }
    let mut mix = device.to_vec();
    let channels = u32::from(u16::from_le_bytes([device[2], device[3]]));
    let (rate, block) = (rate_of(device), channels * 4);
    mix[8..12].copy_from_slice(&(rate * block).to_le_bytes());
    mix[12..14].copy_from_slice(&(block as u16).to_le_bytes());
    mix[14..16].copy_from_slice(&32u16.to_le_bytes());
    mix[18..20].copy_from_slice(&32u16.to_le_bytes());
    mix[24..40].copy_from_slice(&FLOAT);
    Some(mix)
}

impl Audio {
    fn level_of(&self, id: &str) -> Option<(f32, bool)> {
        let id = windows::core::HSTRING::from(id);
        // SAFETY: COM calls on live interfaces.
        unsafe {
            let volume: IAudioEndpointVolume = self.devices.GetDevice(PCWSTR(id.as_ptr())).ok()?.Activate(CLSCTX_ALL, None).ok()?;
            Some((volume.GetMasterVolumeLevelScalar().ok()?, volume.GetMute().ok()?.as_bool()))
        }
    }

    /// Plays a short, soft tone on the default output through the same route apps
    /// use, so hearing it proves that route. False if the output refused it.
    pub fn test_tone(&self) -> Result<bool> {
        use windows::Win32::Media::Audio::{AUDCLNT_SHAREMODE_SHARED, IAudioClient, IAudioRenderClient};
        const SECONDS: f32 = 2.0;
        const LOUDNESS: f32 = 0.12;
        // SAFETY: COM calls on live interfaces; samples go in the buffer Windows lends.
        unsafe {
            let client: IAudioClient = self.devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            let (channels, rate, bits) = ((*format).nChannels as usize, (*format).nSamplesPerSec as f32, (*format).wBitsPerSample);
            let opened = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 2_000_000, 0, format, None);
            CoTaskMemFree(Some(format as *const _));
            if opened.is_err() || bits != 32 {
                return Ok(false);
            }
            let size = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            client.Start()?;
            let total = (SECONDS * rate) as u32;
            let mut made = 0u32;
            while made < total {
                let free = (size - client.GetCurrentPadding()?).min(total - made);
                if free > 0 {
                    let buffer = render.GetBuffer(free)? as *mut f32;
                    for i in 0..free {
                        let at = (made + i) as f32 / rate;
                        // In and out gently, so it doesn't click.
                        let edge = (at / 0.08).min((SECONDS - at) / 0.08).clamp(0.0, 1.0);
                        let sample = LOUDNESS * edge * (at * 440.0 * std::f32::consts::TAU).sin();
                        for channel in 0..channels {
                            buffer.add(i as usize * channels + channel).write(sample);
                        }
                    }
                    render.ReleaseBuffer(free, 0)?;
                    made += free;
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
            client.Stop()?;
        }
        Ok(true)
    }

    /// Whether a shared stream, the kind every app plays through, opens on this
    /// output. Nothing starts, so nothing is heard.
    fn opens(&self, id: &str) -> bool {
        let id = windows::core::HSTRING::from(id);
        // SAFETY: COM calls on live interfaces; the format is freed after use.
        unsafe {
            let Ok(client) = self.devices.GetDevice(PCWSTR(id.as_ptr())).and_then(|d| d.Activate::<windows::Win32::Media::Audio::IAudioClient>(CLSCTX_ALL, None)) else { return false };
            let Ok(format) = client.GetMixFormat() else { return false };
            let opened = client.Initialize(windows::Win32::Media::Audio::AUDCLNT_SHAREMODE_SHARED, 0, 2_000_000, 0, format, None).is_ok();
            CoTaskMemFree(Some(format as *const _));
            opened
        }
    }

    /// How every connected output is doing.
    pub fn output_health(&self) -> Result<Vec<Health>> {
        // SAFETY: Windows' own policy object, created and used on this thread.
        let policy: IPolicyConfig = unsafe { CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)? };
        let mut out = Vec::new();
        for output in self.outputs()? {
            let id = windows::core::HSTRING::from(output.id.as_str());
            // SAFETY: a live policy object and device id.
            let (device, mixer) = unsafe { (policy::device_format(&policy, PCWSTR(id.as_ptr())), policy::mix_format(&policy, PCWSTR(id.as_ptr()))) };
            out.push(Health {
                opens: self.opens(&output.id),
                device_hz: device.as_deref().map_or(0, rate_of),
                mixer_hz: mixer.as_deref().map_or(0, rate_of),
                volume: self.level_of(&output.id).map_or(0.0, |l| l.0),
                muted: self.level_of(&output.id).is_some_and(|l| l.1),
                name: output.name,
                id: output.id,
            });
        }
        Ok(out)
    }

    /// Brings the mixer's format back in line with the device, then says whether
    /// a stream opens now. The device's own format is left as it is.
    pub fn repair_output(&self, id: &str) -> Result<bool> {
        let wide = windows::core::HSTRING::from(id);
        // SAFETY: Windows' own policy object, created and used on this thread.
        unsafe {
            let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
            let Some(mut device) = policy::device_format(&policy, PCWSTR(wide.as_ptr())) else { return Ok(false) };
            let Some(mut mix) = mixer_format_for(&device) else { return Ok(false) };
            policy::set_formats(&policy, PCWSTR(wide.as_ptr()), &mut device, &mut mix).ok()?;
        }
        Ok(self.opens(id))
    }

    /// Joins (or starts) a single-threaded COM apartment on this thread.
    pub fn new() -> Result<Self> {
        // SAFETY: COM initialisation and object creation on the calling thread.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            Ok(Self { devices: CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?, output: RefCell::new(None) })
        }
    }

    fn endpoint(&self, flow: EDataFlow, role: ERole) -> Result<IAudioEndpointVolume> {
        // SAFETY: COM calls on live interfaces.
        unsafe { self.devices.GetDefaultAudioEndpoint(flow, role)?.Activate(CLSCTX_ALL, None) }
    }

    /// The default output may have changed: the next call looks it up again.
    pub fn forget_output(&self) {
        *self.output.borrow_mut() = None;
    }

    fn output(&self) -> Result<IAudioEndpointVolume> {
        if let Some(output) = self.output.borrow().as_ref() {
            return Ok(output.clone());
        }
        let output = self.endpoint(eRender, eMultimedia)?;
        *self.output.borrow_mut() = Some(output.clone());
        Ok(output)
    }

    /// Runs `work` on the default output, and once more on a fresh one if it
    /// fails: a device that went away fails every call.
    fn with_output<T>(&self, work: impl Fn(&IAudioEndpointVolume) -> Result<T>) -> Result<T> {
        work(&self.output()?).or_else(|_| {
            self.forget_output();
            work(&self.output()?)
        })
    }

    /// Moves master volume by `delta` percent; returns the new level (0..=1).
    pub fn master_step(&self, delta: i8) -> Result<f32> {
        self.step_output(delta, &OWN_CHANGE)
    }

    /// As [`Audio::master_step`], for a volume key.
    pub fn master_key_step(&self, delta: i8) -> Result<f32> {
        self.step_output(delta, &KEY_CHANGE)
    }

    fn step_output(&self, delta: i8, context: &GUID) -> Result<f32> {
        // SAFETY: COM calls on a live interface; `context` outlives them.
        self.with_output(|ep| unsafe {
            let level = (ep.GetMasterVolumeLevelScalar()? + delta as f32 / 100.0).clamp(0.0, 1.0);
            ep.SetMasterVolumeLevelScalar(level, context)?;
            if level > 0.0 && ep.GetMute()?.as_bool() {
                ep.SetMute(false, context)?;
            }
            Ok(level)
        })
    }

    /// Sets master volume (0..=1).
    pub fn set_master(&self, level: f32) -> Result<()> {
        // SAFETY: COM calls on a live interface.
        self.with_output(|ep| unsafe {
            ep.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), &OWN_CHANGE)?;
            if level > 0.0 && ep.GetMute()?.as_bool() {
                ep.SetMute(false, &OWN_CHANGE)?;
            }
            Ok(())
        })
    }

    /// Sets one app's volume (0..=1) by moving it from where it is.
    pub fn set_app(&self, exe: &str, level: f32) -> Result<()> {
        let now = self.app_sounds()?.into_iter().find(|a| a.exe.eq_ignore_ascii_case(exe)).map_or(level, |a| a.level);
        let delta = ((level - now) * 100.0).round().clamp(-100.0, 100.0) as i8;
        if delta != 0 {
            self.app_step(exe, delta)?;
        }
        Ok(())
    }

    /// Toggles master mute; returns true when now muted.
    pub fn master_mute_toggle(&self) -> Result<bool> {
        self.toggle_output_mute(&OWN_CHANGE)
    }

    /// As [`Audio::master_mute_toggle`], for a mute key.
    pub fn master_key_mute(&self) -> Result<bool> {
        self.toggle_output_mute(&KEY_CHANGE)
    }

    fn toggle_output_mute(&self, context: &GUID) -> Result<bool> {
        // SAFETY: COM calls on a live interface; `context` outlives them.
        self.with_output(|ep| unsafe {
            let muted = !ep.GetMute()?.as_bool();
            ep.SetMute(muted, context)?;
            Ok(muted)
        })
    }

    /// Mutes or unmutes every microphone together (what an app records from
    /// may not be the default one); returns true when now muted.
    pub fn mic_toggle(&self) -> Result<bool> {
        // SAFETY: COM calls on live interfaces; a mic that refuses is skipped.
        unsafe {
            let muted = !self.endpoint(eCapture, eConsole)?.GetMute()?.as_bool();
            let mics = self.devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
            for i in 0..mics.GetCount()? {
                if let Ok(ep) = mics.Item(i).and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)) {
                    let _ = ep.SetMute(muted, ptr::null());
                }
            }
            Ok(muted)
        }
    }

    /// Whether the microphone is muted.
    pub fn mic_muted(&self) -> Result<bool> {
        // SAFETY: COM calls on a live interface.
        unsafe { Ok(self.endpoint(eCapture, eConsole)?.GetMute()?.as_bool()) }
    }

    /// Master volume level (0..=1) and mute, without changing them.
    pub fn master(&self) -> Result<(f32, bool)> {
        // SAFETY: COM calls on a live interface.
        self.with_output(|ep| unsafe { Ok((ep.GetMasterVolumeLevelScalar()?, ep.GetMute()?.as_bool())) })
    }

    /// Moves every app's volume except process `pid` (the game in front) by
    /// `delta` percent; returns the loudest new level.
    pub fn others_step(&self, pid: u32, delta: i8) -> Result<Option<f32>> {
        let mut level: Option<f32> = None;
        // SAFETY: COM calls on live interfaces; failures on single sessions are skipped.
        unsafe {
            let device = self.devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let list = manager.GetSessionEnumerator()?;
            for i in 0..list.GetCount()? {
                let Ok(control) = list.GetSession(i) else { continue };
                let Ok(control2) = control.cast::<IAudioSessionControl2>() else { continue };
                // System sounds and the game itself stay as they are.
                if control2.IsSystemSoundsSession().0 == 0 || control2.GetProcessId().is_ok_and(|p| p == pid || p == 0) {
                    continue;
                }
                let Ok(volume) = control.cast::<ISimpleAudioVolume>() else { continue };
                let Ok(old) = volume.GetMasterVolume() else { continue };
                let new = (old + delta as f32 / 100.0).clamp(0.0, 1.0);
                if volume.SetMasterVolume(new, ptr::null()).is_ok() {
                    level = Some(level.map_or(new, |l: f32| l.max(new)));
                }
            }
        }
        Ok(level)
    }

    /// Audio sessions on the default output whose process is `exe`.
    fn sessions_of(&self, exe: &str) -> Result<Vec<ISimpleAudioVolume>> {
        let mut found = Vec::new();
        // SAFETY: COM calls on live interfaces; failures on single sessions are skipped.
        unsafe {
            let device = self.devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let list = manager.GetSessionEnumerator()?;
            for i in 0..list.GetCount()? {
                let Ok(control) = list.GetSession(i) else { continue };
                let Ok(control2) = control.cast::<IAudioSessionControl2>() else { continue };
                let Ok(pid) = control2.GetProcessId() else { continue };
                if pid != 0 && exe_of(pid).is_some_and(|e| e.eq_ignore_ascii_case(exe)) {
                    if let Ok(volume) = control.cast::<ISimpleAudioVolume>() {
                        found.push(volume);
                    }
                }
            }
        }
        Ok(found)
    }

    /// Mutes the programs `is` names that can be heard, adding them to
    /// `held`: heard again when that goes.
    pub fn hush(&self, is: &dyn Fn(&str) -> bool, held: &mut Hushed) {
        // SAFETY: COM calls on live interfaces; failures on single sessions are skipped.
        unsafe {
            let Ok(manager) = self.devices.GetDefaultAudioEndpoint(eRender, eMultimedia).and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)) else { return };
            let Ok(list) = manager.GetSessionEnumerator() else { return };
            for i in 0..list.GetCount().unwrap_or(0) {
                let Ok(control) = list.GetSession(i) else { continue };
                let Ok(pid) = control.cast::<IAudioSessionControl2>().and_then(|c| c.GetProcessId()) else { continue };
                if pid == 0 || !exe_of(pid).is_some_and(|e| is(&e)) {
                    continue;
                }
                let Ok(volume) = control.cast::<ISimpleAudioVolume>() else { continue };
                if volume.GetMute().is_ok_and(|m| !m.as_bool()) && volume.SetMute(true, ptr::null()).is_ok() {
                    held.0.push(volume);
                }
            }
        }
    }

    /// Moves an app's volume by `delta` percent. `None` when the app has no
    /// audio session (it has never played sound since it started).
    pub fn app_step(&self, exe: &str, delta: i8) -> Result<Option<f32>> {
        let sessions = self.sessions_of(exe)?;
        let mut level = None;
        for s in &sessions {
            // SAFETY: COM calls on a live interface.
            unsafe {
                let new = (s.GetMasterVolume()? + delta as f32 / 100.0).clamp(0.0, 1.0);
                s.SetMasterVolume(new, ptr::null())?;
                if new > 0.0 && s.GetMute()?.as_bool() {
                    s.SetMute(false, ptr::null())?;
                }
                level.get_or_insert(new);
            }
        }
        Ok(level)
    }

    /// The sessions of one app among those with windows: its own processes'
    /// and those of the ones they started (a browser's sound comes from a
    /// child, a web app's from its WebView), on every output that's on.
    /// `apps` are the window processes of all of them, `mine` this app's.
    fn sessions_under(&self, mine: &[u32], apps: &[u32]) -> Result<Vec<ISimpleAudioVolume>> {
        let running: Vec<(u32, u32)> = crate::process::list().into_iter().map(|p| (p.pid, p.parent)).collect();
        let mut found = Vec::new();
        // SAFETY: COM calls on live interfaces; failures on single outputs and sessions are skipped.
        unsafe {
            let outputs = self.devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for d in 0..outputs.GetCount()? {
                let Ok(manager) = outputs.Item(d).and_then(|device| device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)) else { continue };
                let Ok(list) = manager.GetSessionEnumerator() else { continue };
                for i in 0..list.GetCount().unwrap_or(0) {
                    let Ok(control) = list.GetSession(i) else { continue };
                    let Ok(control2) = control.cast::<IAudioSessionControl2>() else { continue };
                    let Ok(pid) = control2.GetProcessId() else { continue };
                    if pid == 0 || !owner(pid, apps, &running).is_some_and(|app| mine.contains(&app)) {
                        continue;
                    }
                    if let Ok(volume) = control.cast::<ISimpleAudioVolume>() {
                        found.push(volume);
                    }
                }
            }
        }
        Ok(found)
    }

    /// Turns one app's volume by `step` (of 1), all its sessions to the same
    /// level; any turn unmutes it. The new level, or none when it has no
    /// sound. For `mine` and `apps` see [`Self::sessions_under`].
    pub fn turn_under(&self, mine: &[u32], apps: &[u32], step: f32) -> Result<Option<f32>> {
        let sessions = self.sessions_under(mine, apps)?;
        // SAFETY: COM calls on live interfaces.
        unsafe {
            let Some(now) = sessions.iter().filter_map(|s| s.GetMasterVolume().ok()).reduce(f32::max) else { return Ok(None) };
            let new = (now + step).clamp(0.0, 1.0);
            for s in &sessions {
                let _ = s.SetMasterVolume(new, ptr::null());
                if s.GetMute().is_ok_and(|m| m.as_bool()) {
                    let _ = s.SetMute(false, ptr::null());
                }
            }
            Ok(Some(new))
        }
    }

    /// Mutes one app, or lets it be heard again: its level, and whether it's
    /// now muted. None when it has no sound.
    pub fn mute_under(&self, mine: &[u32], apps: &[u32]) -> Result<Option<(f32, bool)>> {
        let sessions = self.sessions_under(mine, apps)?;
        // SAFETY: COM calls on live interfaces.
        unsafe {
            let Some(level) = sessions.iter().filter_map(|s| s.GetMasterVolume().ok()).reduce(f32::max) else { return Ok(None) };
            let muted = !sessions.iter().all(|s| s.GetMute().is_ok_and(|m| m.as_bool()));
            for s in &sessions {
                let _ = s.SetMute(muted, ptr::null());
            }
            Ok(Some((level, muted)))
        }
    }

    /// Sound outputs that are plugged in or connected, the default one marked.
    pub fn outputs(&self) -> Result<Vec<Output>> {
        // SAFETY: COM calls on live interfaces; strings are copied, then freed.
        unsafe {
            let default = self.devices.GetDefaultAudioEndpoint(eRender, eMultimedia).ok().and_then(|d| id_of(&d));
            let list = self.devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            let mut out = Vec::new();
            for i in 0..list.GetCount()? {
                let Ok(device) = list.Item(i) else { continue };
                let Some(id) = id_of(&device) else { continue };
                let store = device.OpenPropertyStore(STGM_READ).ok();
                let name = store.as_ref().and_then(|s| s.GetValue(&FRIENDLY_NAME).ok()).and_then(|v| PropVariantToStringAlloc(&v).ok()).and_then(|p| {
                    let text = p.to_string().ok();
                    CoTaskMemFree(Some(p.0 as *const _));
                    text
                });
                let form = store.as_ref().and_then(|s| s.GetValue(&FORM_FACTOR).ok()).and_then(|v| PropVariantToUInt32(&v).ok());
                out.push(Output {
                    default: default.as_deref() == Some(id.as_str()),
                    name: name.unwrap_or_else(|| "Sound output".into()),
                    // Headphones (3) and headsets (5).
                    headphones: matches!(form, Some(3 | 5)),
                    container: crate::bt_audio::container_of(&device),
                    id,
                });
            }
            Ok(out)
        }
    }

    /// Makes `id` the default output for everything (apps follow it, the way
    /// they do when you pick a device in Windows' sound settings).
    pub fn set_default_output(&self, id: &str) -> Result<()> {
        crate::audio_log::note_own_change();
        let id = windows::core::HSTRING::from(id);
        // SAFETY: Windows' own policy object, created and used on this thread.
        unsafe {
            let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
            for role in [eConsole, eMultimedia, eCommunications] {
                policy::set_default(&policy, PCWSTR(id.as_ptr()), role).ok()?;
            }
        }
        Ok(())
    }

    /// Makes `id` the default output for apps, and for calls only if `calls`.
    pub fn set_output_for(&self, id: &str, calls: bool) -> Result<()> {
        if calls {
            return self.set_default_output(id);
        }
        crate::audio_log::note_own_change();
        let id = windows::core::HSTRING::from(id);
        // SAFETY: Windows' own policy object, created and used on this thread.
        unsafe {
            let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
            for role in [eConsole, eMultimedia] {
                policy::set_default(&policy, PCWSTR(id.as_ptr()), role).ok()?;
            }
        }
        Ok(())
    }

    /// The microphones that are connected, and which is the default for calls.
    pub fn mics(&self) -> Result<Vec<Mic>> {
        // SAFETY: COM calls on live interfaces; strings are copied, then freed.
        unsafe {
            let default = self.devices.GetDefaultAudioEndpoint(eCapture, eCommunications).ok().and_then(|d| id_of(&d));
            let list = self.devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
            let mut out = Vec::new();
            for i in 0..list.GetCount()? {
                let Ok(device) = list.Item(i) else { continue };
                let Some(id) = id_of(&device) else { continue };
                let name = device.OpenPropertyStore(STGM_READ).ok().and_then(|s| s.GetValue(&FRIENDLY_NAME).ok()).and_then(|v| PropVariantToStringAlloc(&v).ok()).and_then(|p| {
                    let text = p.to_string().ok();
                    CoTaskMemFree(Some(p.0 as *const _));
                    text
                });
                out.push(Mic {
                    default: default.as_deref() == Some(id.as_str()),
                    name: name.unwrap_or_else(|| "Microphone".into()),
                    container: crate::bt_audio::container_of(&device),
                    bus: crate::bt_audio::bus_of(&device).unwrap_or_default(),
                    id,
                });
            }
            Ok(out)
        }
    }

    /// Makes `id` the microphone for everything.
    pub fn set_mic(&self, id: &str) -> Result<()> {
        crate::audio_log::note_own_change();
        let id = windows::core::HSTRING::from(id);
        // SAFETY: Windows' own policy object, created and used on this thread.
        unsafe {
            let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
            for role in [eConsole, eMultimedia, eCommunications] {
                policy::set_default(&policy, PCWSTR(id.as_ptr()), role).ok()?;
            }
        }
        Ok(())
    }

    /// Programs playing on an output that isn't the default: they didn't follow.
    pub fn stranded(&self) -> Result<Vec<(String, String)>> {
        let mut out = Vec::new();
        for output in self.outputs()?.into_iter().filter(|o| !o.default) {
            let id = windows::core::HSTRING::from(output.id.as_str());
            // SAFETY: COM calls on live interfaces; failures on single sessions are skipped.
            unsafe {
                let device = self.devices.GetDevice(PCWSTR(id.as_ptr()))?;
                let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
                let list = manager.GetSessionEnumerator()?;
                for i in 0..list.GetCount()? {
                    let Ok(control) = list.GetSession(i) else { continue };
                    let Ok(control2) = control.cast::<IAudioSessionControl2>() else { continue };
                    let playing = control.GetState().is_ok_and(|s| s.0 == 1);
                    if !playing || control2.IsSystemSoundsSession().0 == 0 {
                        continue;
                    }
                    let Ok(pid) = control2.GetProcessId() else { continue };
                    if let Some(path) = (pid != 0).then(|| crate::focus::path_of(pid)).flatten() {
                        out.push((path.rsplit('\\').next().unwrap_or(&path).to_string(), output.name.clone()));
                    }
                }
            }
        }
        Ok(out)
    }

    /// Apps with sound on the default output, one entry per program.
    pub fn app_sounds(&self) -> Result<Vec<AppSound>> {
        let mut out: Vec<AppSound> = Vec::new();
        // SAFETY: COM calls on live interfaces; failures on single sessions are skipped.
        unsafe {
            let device = self.devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let list = manager.GetSessionEnumerator()?;
            for i in 0..list.GetCount()? {
                let Ok(control) = list.GetSession(i) else { continue };
                let Ok(control2) = control.cast::<IAudioSessionControl2>() else { continue };
                if control2.IsSystemSoundsSession().0 == 0 {
                    continue;
                }
                let Ok(pid) = control2.GetProcessId() else { continue };
                let Some(path) = (pid != 0).then(|| crate::focus::path_of(pid)).flatten() else { continue };
                let Ok(volume) = control.cast::<ISimpleAudioVolume>() else { continue };
                let level = volume.GetMasterVolume().unwrap_or(1.0);
                let muted = volume.GetMute().is_ok_and(|m| m.as_bool());
                let playing = control.GetState().is_ok_and(|s| s.0 == 1);
                let exe = path.rsplit('\\').next().unwrap_or(&path).to_string();
                match out.iter_mut().find(|a| a.exe.eq_ignore_ascii_case(&exe)) {
                    Some(a) => a.playing |= playing,
                    None => out.push(AppSound { exe, path, level, muted, playing }),
                }
            }
        }
        // What plays now first.
        out.sort_by_key(|a| !a.playing);
        Ok(out)
    }

    /// Toggles an app's mute. `None` when the app has no audio session.
    pub fn app_mute_toggle(&self, exe: &str) -> Result<Option<bool>> {
        let sessions = self.sessions_of(exe)?;
        let Some(first) = sessions.first() else { return Ok(None) };
        // SAFETY: COM calls on live interfaces.
        unsafe {
            let muted = !first.GetMute()?.as_bool();
            for s in &sessions {
                s.SetMute(muted, ptr::null())?;
            }
            Ok(Some(muted))
        }
    }
}

/// The app a process belongs to: itself, or the nearest one above it with a
/// window, among `apps`. `running` is every process with its parent.
fn owner(pid: u32, apps: &[u32], running: &[(u32, u32)]) -> Option<u32> {
    let mut at = pid;
    // A parent's number can be used again once it's gone, so a chain may
    // come round on itself.
    for _ in 0..16 {
        if apps.contains(&at) {
            return Some(at);
        }
        at = running.iter().find(|(p, _)| *p == at)?.1;
    }
    None
}

#[cfg(test)]
mod owner_tests {
    use super::owner;

    #[test]
    fn a_childs_sound_is_its_nearest_apps() {
        // 10 a browser with a sound process 11; 20 a game it started, with 21 under it.
        let running = [(1, 0), (10, 1), (11, 10), (20, 10), (21, 20), (30, 31), (31, 30)];
        let apps = [10, 20];
        assert_eq!(owner(10, &apps, &running), Some(10));
        assert_eq!(owner(11, &apps, &running), Some(10));
        assert_eq!(owner(21, &apps, &running), Some(20), "not the browser's");
        assert_eq!(owner(1, &apps, &running), None);
        assert_eq!(owner(30, &apps, &running), None, "parents in a ring end");
        assert_eq!(owner(99, &apps, &running), None, "gone");
    }
}

#[cfg(test)]
mod health_tests {
    use super::*;

    fn health(opens: bool, device_hz: u32, mixer_hz: u32) -> Health {
        Health { id: String::new(), name: String::new(), opens, device_hz, mixer_hz, volume: 1.0, muted: false }
    }

    #[test]
    fn only_a_refused_stream_with_a_stale_mixer_is_repairable() {
        assert!(health(false, 48000, 44100).repairable());
        assert!(!health(true, 48000, 44100).repairable(), "it works, so it's left alone");
        assert!(!health(false, 48000, 48000).repairable(), "the rates agree, so that isn't the fault");
        assert!(!health(false, 0, 44100).repairable(), "nothing to go by");
    }

    /// 2 channels at 48000 Hz, 16-bit PCM, as Windows saves it for Bluetooth.
    fn saved() -> Vec<u8> {
        let mut f = vec![0u8; 40];
        f[0..2].copy_from_slice(&0xFFFEu16.to_le_bytes());
        f[2..4].copy_from_slice(&2u16.to_le_bytes());
        f[4..8].copy_from_slice(&48000u32.to_le_bytes());
        f[8..12].copy_from_slice(&192000u32.to_le_bytes());
        f[12..14].copy_from_slice(&4u16.to_le_bytes());
        f[14..16].copy_from_slice(&16u16.to_le_bytes());
        f[16..18].copy_from_slice(&22u16.to_le_bytes());
        f[18..20].copy_from_slice(&16u16.to_le_bytes());
        f[20..24].copy_from_slice(&3u32.to_le_bytes());
        f[24] = 1;
        f
    }

    #[test]
    fn the_mixer_gets_the_devices_rate_in_float() {
        let mix = mixer_format_for(&saved()).unwrap();
        assert_eq!(rate_of(&mix), 48000);
        assert_eq!(u32::from_le_bytes([mix[8], mix[9], mix[10], mix[11]]), 384000);
        assert_eq!(u16::from_le_bytes([mix[12], mix[13]]), 8);
        assert_eq!(u16::from_le_bytes([mix[14], mix[15]]), 32);
        assert_eq!(u16::from_le_bytes([mix[18], mix[19]]), 32);
        assert_eq!(mix[20..24], 3u32.to_le_bytes(), "the channels stay as they were");
        assert_eq!(mix[24..40], FLOAT);
        assert_eq!(mix.len(), 40);
    }

    #[test]
    fn a_format_it_does_not_recognise_is_left_alone() {
        assert_eq!(mixer_format_for(&[0u8; 18]), None);
        let mut plain = saved();
        plain[0] = 1;
        plain[1] = 0;
        assert_eq!(mixer_format_for(&plain), None);
    }
}

/// The default output's level as it plays: Windows' own peak meter, as the
/// volume mixer shows it. Read only while something wants it (Project Night Sky
/// Start's VU needle while music plays); nothing is played or changed.
pub struct Meter {
    meter: windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation,
}

impl Meter {
    /// The default output's meter, if there is an output.
    pub fn output() -> Option<Self> {
        // SAFETY: COM on the calling thread (joined as it is, if it already
        // is), then plain calls on live interfaces.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let meter = devices.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?.Activate(CLSCTX_ALL, None).ok()?;
            Some(Self { meter })
        }
    }

    /// The peak now, 0 to 1; none once the output has gone.
    pub fn peak(&self) -> Option<f32> {
        // SAFETY: a plain call on a live interface.
        unsafe { self.meter.GetPeakValue() }.ok().map(|p| p.clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod meter_tests {
    /// Where there's an output, its peak reads between 0 and 1 (nothing played).
    #[test]
    fn the_output_meter_reads_between_nothing_and_full() {
        if let Some(m) = super::Meter::output() {
            let p = m.peak().expect("a reading");
            assert!((0.0..=1.0).contains(&p), "{p}");
        }
    }
}
