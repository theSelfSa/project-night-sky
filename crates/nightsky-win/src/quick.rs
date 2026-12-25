//! What Project Night Sky's Quick Settings switches, beside Wi-Fi and Bluetooth
//! ([`crate::system`]): airplane mode, night light, Do Not Disturb, the
//! mobile hotspot, energy saver and the accessibility shortcuts. Each is read
//! from Windows itself, every time it's asked, so the panel shows the truth;
//! a switch the PC hasn't got (no hotspot, no battery) reads as `None`.
//!
//! Setting goes through [`Switches`], so the app's side can be tested with a
//! fake and the user's settings are never touched by a test.
#![allow(non_snake_case)]

/// One of the accessibility shortcuts, as Windows' own Quick Settings has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Access {
    Magnifier,
    ColorFilters,
    Narrator,
    MonoAudio,
    LiveCaptions,
    StickyKeys,
}

impl Access {
    pub const ALL: [Access; 6] = [Access::Magnifier, Access::ColorFilters, Access::Narrator, Access::MonoAudio, Access::LiveCaptions, Access::StickyKeys];

    pub fn name(self) -> &'static str {
        match self {
            Access::Magnifier => "Magnifier",
            Access::ColorFilters => "Color filters",
            Access::Narrator => "Narrator",
            Access::MonoAudio => "Mono audio",
            Access::LiveCaptions => "Live captions",
            Access::StickyKeys => "Sticky keys",
        }
    }
}

/// A switch of Quick Settings that isn't a radio of [`crate::system`]'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Toggle {
    Airplane,
    NightLight,
    DoNotDisturb,
    Hotspot,
    EnergySaver,
    Access(Access),
}

/// The switches as Windows has them now. `None`: this PC hasn't got it, or
/// Windows wouldn't say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub airplane: Option<bool>,
    pub night_light: Option<bool>,
    pub dnd: Option<bool>,
    pub hotspot: Option<bool>,
    pub saver: Option<bool>,
    /// Each shortcut that can be read, and whether it's on.
    pub access: Vec<(Access, bool)>,
}

impl State {
    /// What `toggle` reads now.
    pub fn get(&self, toggle: Toggle) -> Option<bool> {
        match toggle {
            Toggle::Airplane => self.airplane,
            Toggle::NightLight => self.night_light,
            Toggle::DoNotDisturb => self.dnd,
            Toggle::Hotspot => self.hotspot,
            Toggle::EnergySaver => self.saver,
            Toggle::Access(a) => self.access.iter().find(|(x, _)| *x == a).map(|(_, on)| *on),
        }
    }
}

/// Turns a switch on or off. The real one is [`Windows`], made and used on
/// one thread; tests use a fake.
pub trait Switches {
    fn set(&mut self, toggle: Toggle, on: bool) -> Result<(), String>;
}

// ---------------------------------------------------------------- Windows
//
// Found and read (never set) on build 26300 before this was written. None of
// these is documented except sticky keys, the power status and the hotspot's
// WinRT class:
// - the Settings app's own data model (`SystemSettings.DataModel.
//   SettingsDatabase`): night light, energy saver, colour filters, mono
//   audio, Magnifier and Narrator, as Morphic sets them;
// - `IQuietHoursSettings` (Do Not Disturb), as Telegram Desktop does;
// - `IRadioManager` (airplane mode), as RadioMan does.

use std::collections::HashMap;
use std::ffi::c_void;

use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::core::{GUID, HRESULT, HSTRING, IInspectable, Interface, PCWSTR, PWSTR};

#[windows::core::interface("d68a97b7-4f47-4cb6-9e1f-a01c1232f755")]
unsafe trait ISettingsDatabase: windows::core::IUnknown {
    // IInspectable's own three, so every slot lands where Windows has it.
    fn GetIids(&self, count: *mut u32, iids: *mut *mut GUID) -> HRESULT;
    fn GetRuntimeClassName(&self, name: *mut *mut c_void) -> HRESULT;
    fn GetTrustLevel(&self, level: *mut i32) -> HRESULT;
    fn GetSetting(&self, id: *mut c_void, item: *mut *mut c_void) -> HRESULT;
}

#[windows::core::interface("40c037cc-d8bf-489e-8697-d66baa3221bf")]
unsafe trait ISettingItem: windows::core::IUnknown {
    // IInspectable's own three, so every slot lands where Windows has it.
    fn GetIids(&self, count: *mut u32, iids: *mut *mut GUID) -> HRESULT;
    fn GetRuntimeClassName(&self, name: *mut *mut c_void) -> HRESULT;
    fn GetTrustLevel(&self, level: *mut i32) -> HRESULT;
    fn get_Id(&self, id: *mut *mut c_void) -> HRESULT;
    fn get_Type(&self, kind: *mut i32) -> HRESULT;
    fn get_IsSetByGroupPolicy(&self, set: *mut bool) -> HRESULT;
    fn get_IsEnabled(&self, enabled: *mut bool) -> HRESULT;
    fn get_IsApplicable(&self, applicable: *mut bool) -> HRESULT;
    fn get_Description(&self, text: *mut *mut c_void) -> HRESULT;
    fn get_IsUpdating(&self, updating: *mut bool) -> HRESULT;
    fn GetValue(&self, name: *mut c_void, value: *mut *mut c_void) -> HRESULT;
    fn SetValue(&self, name: *mut c_void, value: *mut c_void) -> HRESULT;
}

#[windows::core::interface("6bff4732-81ec-4ffb-ae67-b6c1bc29631f")]
unsafe trait IQuietHoursSettings: windows::core::IUnknown {
    fn get_UserSelectedProfile(&self, id: *mut PWSTR) -> HRESULT;
    fn put_UserSelectedProfile(&self, id: PCWSTR) -> HRESULT;
    fn GetProfile(&self, id: PCWSTR, profile: *mut *mut c_void) -> HRESULT;
    fn GetAllProfileData(&self, count: *mut u32, data: *mut c_void) -> HRESULT;
    fn GetDisplayNameForProfile(&self, id: PCWSTR, name: *mut PWSTR) -> HRESULT;
    fn get_QuietMomentsManager(&self, manager: *mut *mut c_void) -> HRESULT;
    fn get_OffProfileId(&self, id: *mut PWSTR) -> HRESULT;
    fn get_ActiveQuietMomentProfile(&self, id: *mut PWSTR) -> HRESULT;
    fn put_ActiveQuietMomentProfile(&self, id: PCWSTR) -> HRESULT;
    fn get_ActiveProfile(&self, id: *mut PWSTR) -> HRESULT;
}

#[windows::core::interface("db3afbfb-08e6-46c6-aa70-bf9a34c30ab7")]
unsafe trait IRadioManager: windows::core::IUnknown {
    fn IsRMSupported(&self, state: *mut u32) -> HRESULT;
    fn GetUIRadioInstances(&self, list: *mut *mut c_void) -> HRESULT;
    fn GetSystemRadioState(&self, on: *mut i32, changeable: *mut i32, reason: *mut u32) -> HRESULT;
    fn SetSystemRadioState(&self, on: i32) -> HRESULT;
    fn Refresh(&self) -> HRESULT;
}

const QUIET_HOURS: GUID = GUID::from_u128(0xF53321FA_34F8_4B7F_B9A3_361877CB94CF);
const RADIO_MANAGER: GUID = GUID::from_u128(0x581333F6_28DB_41BE_BC7A_FF201F12F3F6);
/// Windows 11's Do Not Disturb lets priority notifications through.
pub const DND_PROFILE: &str = "Microsoft.QuietHoursProfile.PriorityOnly";
const UNRESTRICTED: &str = "Microsoft.QuietHoursProfile.Unrestricted";

const NIGHT_LIGHT: &str = "SystemSettings_Display_BlueLight_ManualToggleQuickAction";
const ENERGY_SAVER: &str = "SystemSettings_BatterySaver_LandingPage_OverrideControl";

/// The Settings app's id for a shortcut, where it has one; the first of
/// several that's there is used (a build may rename one).
fn access_ids(a: Access) -> &'static [&'static str] {
    match a {
        Access::Magnifier => &["SystemSettings_Accessibility_Magnifier_IsEnabled", "SystemSettings_EaseOfAccess_Magnifier_IsEnabled"],
        Access::ColorFilters => &["SystemSettings_Accessibility_ColorFilter_IsEnabled", "SystemSettings_Accessibility_ColorFiltering_IsEnabled"],
        Access::Narrator => &["SystemSettings_Accessibility_Narrator_IsEnabled", "SystemSettings_EaseOfAccess_Narrator_IsEnabled"],
        Access::MonoAudio => &["SystemSettings_Accessibility_IsAudioMonoMixStateEnabled"],
        Access::StickyKeys | Access::LiveCaptions => &[],
    }
}

/// Do Not Disturb is on when the profile chosen, or the one in force (a
/// Focus session leaves the chosen one alone), isn't the off one.
pub fn dnd_on(selected: &str, active: &str, off: &str) -> bool {
    let off = if off.is_empty() { UNRESTRICTED } else { off };
    (!selected.is_empty() && selected != off) || (!active.is_empty() && active != off)
}

/// Airplane mode from the radio manager's first answer: radios on is
/// airplane mode off.
pub fn airplane_from(radios_on: i32) -> bool {
    radios_on == 0
}

/// Sticky keys' flags with the switch set, the rest kept.
pub fn sticky_flags(flags: u32, on: bool) -> u32 {
    const SKF_STICKYKEYSON: u32 = 1;
    if on { flags | SKF_STICKYKEYSON } else { flags & !SKF_STICKYKEYSON }
}

/// The hotspot from the tethering manager: (capability, operational
/// state) as numbers. Not enabled: this PC hasn't got one to offer.
pub fn hotspot_from(capability: i32, state: i32) -> Option<bool> {
    const ENABLED: i32 = 0;
    const ON: i32 = 1;
    const IN_TRANSITION: i32 = 3;
    (capability == ENABLED).then_some(state == ON || state == IN_TRANSITION)
}

fn take_wide(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: a 0-ended string Windows allocated, freed here.
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

fn abi(h: &HSTRING) -> *mut c_void {
    // SAFETY: an HSTRING is its handle; borrowed for the call only.
    unsafe { std::mem::transmute_copy(h) }
}

/// Reads and sets the switches, on the thread that made it (COM's
/// multithreaded apartment). Keeps the Settings data model and the COM
/// objects it opened, so a reading costs a few calls.
pub struct Windows {
    settings: Option<ISettingsDatabase>,
    items: HashMap<&'static str, Option<ISettingItem>>,
    quiet: Option<IQuietHoursSettings>,
    radios: Option<IRadioManager>,
}

impl Windows {
    pub fn new() -> Self {
        // SAFETY: joins this thread to the multithreaded apartment; one
        // already set up is left as it is.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let settings = (|| {
            // SAFETY: activates a class Windows registers for desktop apps.
            let made: IInspectable = unsafe { windows::Win32::System::WinRT::RoActivateInstance(&HSTRING::from("SystemSettings.DataModel.SettingsDatabase")) }.ok()?;
            made.cast::<ISettingsDatabase>().ok()
        })();
        // SAFETY: Windows' own local servers; a missing one only fails.
        let quiet = unsafe { CoCreateInstance(&QUIET_HOURS, None, CLSCTX_LOCAL_SERVER) }.ok();
        let radios = unsafe { CoCreateInstance(&RADIO_MANAGER, None, CLSCTX_LOCAL_SERVER) }.ok();
        Self { settings, items: HashMap::new(), quiet, radios }
    }

    fn item(&mut self, id: &'static str) -> Option<ISettingItem> {
        if let Some(Some(item)) = self.items.get(id) {
            return Some(item.clone());
        }
        let db = self.settings.as_ref()?;
        let mut raw = std::ptr::null_mut();
        let name = HSTRING::from(id);
        // SAFETY: an out pointer of our own; a found item comes back AddRef'd.
        let item = unsafe { db.GetSetting(abi(&name), &mut raw) }.ok().ok().filter(|_| !raw.is_null()).map(|_| unsafe { ISettingItem::from_raw(raw) });
        // A missing id stays missing; one found is kept.
        self.items.insert(id, item.clone());
        item
    }

    /// A Boolean setting of the Settings app: `None` while it isn't
    /// applicable (its handler starts up a moment after it's asked).
    fn get_bool(&mut self, id: &'static str) -> Option<bool> {
        let item = self.item(id)?;
        let mut applicable = false;
        // SAFETY: plain getters with out pointers of our own.
        unsafe {
            item.get_IsApplicable(&mut applicable).ok().ok()?;
            if !applicable {
                return None;
            }
            let mut raw = std::ptr::null_mut();
            let value = HSTRING::from("Value");
            item.GetValue(abi(&value), &mut raw).ok().ok()?;
            if raw.is_null() {
                return None;
            }
            IInspectable::from_raw(raw).cast::<IPropertyValue>().ok()?.GetBoolean().ok()
        }
    }

    fn set_bool(&mut self, id: &'static str, on: bool) -> Result<(), String> {
        let item = self.item(id).ok_or("Windows hasn't got this setting")?;
        let value = PropertyValue::CreateBoolean(on).map_err(|e| e.to_string())?;
        let name = HSTRING::from("Value");
        // SAFETY: the value is borrowed for the call.
        unsafe { item.SetValue(abi(&name), value.as_raw()) }.ok().map_err(|e| e.to_string())
    }

    fn first_bool(&mut self, ids: &'static [&'static str]) -> Option<(&'static str, bool)> {
        ids.iter().find_map(|id| self.get_bool(id).map(|on| (*id, on)))
    }

    fn dnd(&self) -> Option<bool> {
        let q = self.quiet.as_ref()?;
        let (mut selected, mut active, mut off) = (PWSTR::null(), PWSTR::null(), PWSTR::null());
        // SAFETY: getters with out pointers of our own; each string is freed.
        unsafe {
            q.get_UserSelectedProfile(&mut selected).ok().ok()?;
            let _ = q.get_ActiveProfile(&mut active);
            let _ = q.get_OffProfileId(&mut off);
        }
        Some(dnd_on(&take_wide(selected), &take_wide(active), &take_wide(off)))
    }

    fn airplane(&self) -> Option<bool> {
        let r = self.radios.as_ref()?;
        let (mut on, mut changeable, mut reason) = (0, 0, 0);
        // SAFETY: a getter with out pointers of our own.
        unsafe { r.GetSystemRadioState(&mut on, &mut changeable, &mut reason) }.ok().ok()?;
        Some(airplane_from(on))
    }

    fn sticky() -> Option<(u32, bool)> {
        use windows::Win32::UI::Accessibility::STICKYKEYS;
        use windows::Win32::UI::WindowsAndMessaging::{SPI_GETSTICKYKEYS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
        let mut keys = STICKYKEYS { cbSize: size_of::<STICKYKEYS>() as u32, ..Default::default() };
        // SAFETY: fills a struct of ours whose size it's told.
        unsafe { SystemParametersInfoW(SPI_GETSTICKYKEYS, keys.cbSize, Some((&mut keys as *mut STICKYKEYS).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.ok()?;
        Some((keys.dwFlags.0, keys.dwFlags.0 & 1 != 0))
    }

    fn hotspot() -> Option<bool> {
        use windows::Networking::Connectivity::NetworkInformation;
        use windows::Networking::NetworkOperators::NetworkOperatorTetheringManager;
        let profile = NetworkInformation::GetInternetConnectionProfile().ok()?;
        let capability = NetworkOperatorTetheringManager::GetTetheringCapabilityFromConnectionProfile(&profile).ok()?;
        // No hotspot on this PC: nothing more to ask.
        hotspot_from(capability.0, 0)?;
        let manager = NetworkOperatorTetheringManager::CreateFromConnectionProfile(&profile).ok()?;
        hotspot_from(capability.0, manager.TetheringOperationalState().ok()?.0)
    }

    /// Everything, as Windows has it now.
    pub fn read(&mut self) -> State {
        let mut access = Vec::new();
        for a in Access::ALL {
            let on = match a {
                Access::StickyKeys => Self::sticky().map(|(_, on)| on),
                Access::LiveCaptions => Some(crate::process::running("LiveCaptions.exe")),
                _ => self.first_bool(access_ids(a)).map(|(_, on)| on),
            };
            if let Some(on) = on {
                access.push((a, on));
            }
        }
        State {
            airplane: self.airplane(),
            night_light: self.get_bool(NIGHT_LIGHT),
            dnd: self.dnd(),
            hotspot: Self::hotspot(),
            saver: Some(crate::power::saver_on()),
            access,
        }
    }
}

impl Default for Windows {
    fn default() -> Self {
        Self::new()
    }
}

impl Switches for Windows {
    fn set(&mut self, toggle: Toggle, on: bool) -> Result<(), String> {
        let hr = |r: windows::core::Result<()>| r.map_err(|e| e.to_string());
        match toggle {
            Toggle::Airplane => {
                let r = self.radios.as_ref().ok_or("no radio manager")?;
                // SAFETY: plain calls on Windows' radio manager.
                unsafe {
                    hr(r.SetSystemRadioState(i32::from(!on)).ok())?;
                    let _ = r.Refresh();
                }
                Ok(())
            }
            Toggle::NightLight => self.set_bool(NIGHT_LIGHT, on),
            Toggle::EnergySaver => self.set_bool(ENERGY_SAVER, on),
            Toggle::DoNotDisturb => {
                let q = self.quiet.as_ref().ok_or("no quiet hours")?;
                let mut off = PWSTR::null();
                // SAFETY: a getter, then the profile by name, borrowed for the call.
                unsafe {
                    let _ = q.get_OffProfileId(&mut off);
                    let off = take_wide(off);
                    let id = HSTRING::from(if on { DND_PROFILE } else if off.is_empty() { UNRESTRICTED } else { off.as_str() });
                    hr(q.put_UserSelectedProfile(PCWSTR(id.as_ptr())).ok())
                }
            }
            Toggle::Hotspot => {
                use windows::Networking::Connectivity::NetworkInformation;
                use windows::Networking::NetworkOperators::{NetworkOperatorTetheringManager, TetheringOperationStatus};
                let profile = NetworkInformation::GetInternetConnectionProfile().map_err(|_| "no internet connection to share")?;
                let manager = NetworkOperatorTetheringManager::CreateFromConnectionProfile(&profile).map_err(|e| e.to_string())?;
                let op = if on { manager.StartTetheringAsync() } else { manager.StopTetheringAsync() };
                let status = op.and_then(|op| op.join()).and_then(|r| r.Status()).map_err(|e| e.to_string())?;
                if status == TetheringOperationStatus::Success { Ok(()) } else { Err(format!("hotspot: status {}", status.0)) }
            }
            Toggle::Access(Access::StickyKeys) => {
                use windows::Win32::UI::Accessibility::{STICKYKEYS, STICKYKEYS_FLAGS};
                use windows::Win32::UI::WindowsAndMessaging::{SPI_SETSTICKYKEYS, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SystemParametersInfoW};
                let (flags, _) = Self::sticky().ok_or("sticky keys can't be read")?;
                let mut keys = STICKYKEYS { cbSize: size_of::<STICKYKEYS>() as u32, dwFlags: STICKYKEYS_FLAGS(sticky_flags(flags, on)) };
                // SAFETY: a struct of ours whose size it's told.
                hr(unsafe { SystemParametersInfoW(SPI_SETSTICKYKEYS, keys.cbSize, Some((&mut keys as *mut STICKYKEYS).cast()), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) })
            }
            Toggle::Access(Access::LiveCaptions) => {
                if on {
                    crate::shell::open("LiveCaptions.exe").then_some(()).ok_or_else(|| "Live captions didn't start".to_string())
                } else {
                    // Closed as its own close button does.
                    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
                    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
                    for (hwnd, ..) in crate::focus::windows_of("LiveCaptions.exe") {
                        // SAFETY: a message to a window that may close, which only fails.
                        let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut c_void)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                    }
                    Ok(())
                }
            }
            Toggle::Access(a) => {
                let (id, _) = self.first_bool(access_ids(a)).ok_or("Windows hasn't got this setting")?;
                self.set_bool(id, on)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn do_not_disturb_is_any_profile_but_the_off_one() {
        let off = UNRESTRICTED;
        assert!(!dnd_on(off, off, off));
        assert!(dnd_on(DND_PROFILE, off, off), "chosen");
        assert!(dnd_on(off, "Microsoft.QuietHoursProfile.AlarmsOnly", off), "a Focus session in force");
        assert!(!dnd_on(off, "", ""), "no off id given: Unrestricted is off");
        assert!(!dnd_on("", "", off), "nothing read is off");
    }

    #[test]
    fn airplane_mode_is_the_radios_off() {
        assert!(!airplane_from(1));
        assert!(airplane_from(0));
    }

    #[test]
    fn sticky_keys_keep_their_other_flags() {
        assert_eq!(sticky_flags(0x1FA, true), 0x1FB);
        assert_eq!(sticky_flags(0x1FB, false), 0x1FA);
        assert_eq!(sticky_flags(0x1FA, false), 0x1FA);
    }

    #[test]
    fn a_hotspot_is_there_only_when_windows_offers_one() {
        assert_eq!(hotspot_from(0, 2), Some(false), "enabled, off");
        assert_eq!(hotspot_from(0, 1), Some(true));
        assert_eq!(hotspot_from(0, 3), Some(true), "turning on");
        assert_eq!(hotspot_from(2, 1), None, "the hardware can't");
        assert_eq!(hotspot_from(1, 2), None, "group policy");
    }

    #[test]
    fn every_shortcut_has_a_way_to_be_read() {
        for a in Access::ALL {
            assert!(!access_ids(a).is_empty() || matches!(a, Access::StickyKeys | Access::LiveCaptions), "{a:?}");
        }
    }

    /// Reads every switch from Windows and prints it. Never sets anything.
    #[test]
    #[ignore = "live, read only: asks Windows for each Quick Settings switch"]
    fn reads_every_switch_from_windows() {
        let mut w = Windows::new();
        let first = w.read();
        std::thread::sleep(std::time::Duration::from_millis(2500));
        let then = w.read();
        println!("first: {first:?}\nthen:  {then:?}");
        println!("settings data model: {}, quiet hours: {}, radio manager: {}", w.settings.is_some(), w.quiet.is_some(), w.radios.is_some());
        assert!(w.settings.is_some() && w.quiet.is_some() && w.radios.is_some());
        assert!(then.airplane.is_some() && then.night_light.is_some() && then.dnd.is_some() && then.saver.is_some());
        assert_eq!(then.access.len(), Access::ALL.len(), "every shortcut read");
    }
}
