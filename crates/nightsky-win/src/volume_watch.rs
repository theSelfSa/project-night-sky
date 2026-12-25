//! Master volume changes from anywhere (keyboard keys, the flyout, other
//! apps), delivered as they happen by Core Audio. Nothing polls.

use std::sync::Arc;

use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, MMDeviceEnumerator, eMultimedia, eCapture, eCommunications, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
use windows::core::{GUID, PCWSTR, Result, implement};

/// Where a change came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Project Night Sky, which has already shown it.
    Own,
    /// A volume key Project Night Sky took from Windows, which only the watch shows.
    Key,
    /// Anything else: the flyout, a keyboard's own driver, another app.
    Elsewhere,
}

fn origin(context: &GUID) -> Origin {
    match *context {
        crate::audio::OWN_CHANGE => Origin::Own,
        crate::audio::KEY_CHANGE => Origin::Key,
        _ => Origin::Elsewhere,
    }
}

type OnChange = Arc<dyn Fn(f32, bool, Origin) + Send + Sync>;

#[implement(IAudioEndpointVolumeCallback)]
struct Callback {
    on_change: OnChange,
}

impl IAudioEndpointVolumeCallback_Impl for Callback_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        // SAFETY: Core Audio passes valid data for the duration of the call.
        if let Some(d) = unsafe { data.as_ref() } {
            (self.on_change)(d.fMasterVolume, d.bMuted.as_bool(), origin(&d.guidEventContext));
        }
        Ok(())
    }
}

/// Keeps the registration alive; dropping it stops the notifications.
pub struct VolumeWatch {
    endpoint: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl Drop for VolumeWatch {
    fn drop(&mut self) {
        // SAFETY: unregisters the callback registered in `watch`.
        unsafe {
            let _ = self.endpoint.UnregisterControlChangeNotify(&self.callback);
        }
    }
}

#[implement(IMMNotificationClient)]
struct Outputs {
    on_change: Arc<dyn Fn() + Send + Sync>,
    on_outputs: Arc<dyn Fn() + Send + Sync>,
}

impl IMMNotificationClient_Impl for Outputs_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        (self.on_outputs)();
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eMultimedia {
            (self.on_change)();
        }
        if flow == eCapture && role == eCommunications {
            (self.on_outputs)();
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// Keeps the default-output watch alive; dropping it stops it.
pub struct OutputWatch {
    devices: IMMDeviceEnumerator,
    client: IMMNotificationClient,
}

impl Drop for OutputWatch {
    fn drop(&mut self) {
        // SAFETY: unregisters the client registered in `watch_output`.
        unsafe {
            let _ = self.devices.UnregisterEndpointNotificationCallback(&self.client);
        }
    }
}

/// Calls `on_change()` on a Core Audio thread when another output becomes the
/// default (a headset connects, the Sound ring switches). A [`VolumeWatch`]
/// stays on the device it started on, so it has to be made again then; the
/// callback must not do that itself (Core Audio forbids it there), only ask.
/// `on_outputs()` is called the same way when any output comes or goes.
pub fn watch_output(on_change: impl Fn() + Send + Sync + 'static, on_outputs: impl Fn() + Send + Sync + 'static) -> Result<OutputWatch> {
    // SAFETY: COM calls; the client object is kept by the returned watch.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let client: IMMNotificationClient = Outputs { on_change: Arc::new(on_change), on_outputs: Arc::new(on_outputs) }.into();
        devices.RegisterEndpointNotificationCallback(&client)?;
        Ok(OutputWatch { devices, client })
    }
}

/// Calls `on_change(level, muted, origin)` on a Core Audio thread for every
/// change of the default output's volume (the output that is the default now).
pub fn watch(on_change: impl Fn(f32, bool, Origin) + Send + Sync + 'static) -> Result<VolumeWatch> {
    // SAFETY: COM calls; the callback object is kept by the returned watch.
    unsafe {
        // Use the caller's apartment if it has one (the daemon's UI thread is
        // single-threaded); Core Audio calls back on its own threads anyway.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let endpoint: IAudioEndpointVolume = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?.Activate(CLSCTX_ALL, None)?;
        let callback: IAudioEndpointVolumeCallback = Callback { on_change: Arc::new(on_change) }.into();
        endpoint.RegisterControlChangeNotify(&callback)?;
        Ok(VolumeWatch { endpoint, callback })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_says_where_it_came_from() {
        assert_eq!(origin(&crate::audio::OWN_CHANGE), Origin::Own);
        assert_eq!(origin(&crate::audio::KEY_CHANGE), Origin::Key);
        assert_eq!(origin(&GUID::zeroed()), Origin::Elsewhere);
    }
}
