//! Lock, sleep, restart, shut down and sign out; battery and charger events.
//!
//! Restart, shut down and sign out are only reachable through a wheel item
//! that asks for a second click.

use std::os::windows::process::CommandExt;
use std::process::Command;

use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;

/// No console window flashes for `shutdown.exe`.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn shutdown_exe(args: &[&str]) -> bool {
    Command::new("shutdown.exe").args(args).creation_flags(CREATE_NO_WINDOW).spawn().is_ok()
}

/// Whether this session is locked right now.
pub fn session_locked() -> bool {
    use windows::Win32::System::RemoteDesktop::{WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx};
    let (mut data, mut size) = (windows::core::PWSTR::null(), 0);
    // SAFETY: Windows hands over a block of this type, read and then freed here.
    unsafe {
        if WTSQuerySessionInformationW(Some(WTS_CURRENT_SERVER_HANDLE), WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut data, &mut size).is_err() || data.is_null() {
            return false;
        }
        let info = &*(data.0 as *const WTSINFOEXW);
        let locked = info.Level == 1 && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32;
        WTSFreeMemory(data.0.cast());
        locked
    }
}

/// When this session signed in (Windows' FILETIME, 100 ns since 1601): a
/// new sign-in has a new time, a restart of Project Night Sky doesn't.
pub fn signed_in_at() -> Option<u64> {
    use windows::Win32::System::RemoteDesktop::{WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx};
    let (mut data, mut size) = (windows::core::PWSTR::null(), 0);
    // SAFETY: Windows hands over a block of this type, read and then freed here.
    unsafe {
        if WTSQuerySessionInformationW(Some(WTS_CURRENT_SERVER_HANDLE), WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut data, &mut size).is_err() || data.is_null() {
            return None;
        }
        let info = &*(data.0 as *const WTSINFOEXW);
        let at = (info.Level == 1).then_some(info.Data.WTSInfoExLevel1.LogonTime).filter(|t| *t > 0).map(|t| t as u64);
        WTSFreeMemory(data.0.cast());
        at
    }
}

pub fn lock() -> bool {
    // SAFETY: no arguments.
    unsafe { LockWorkStation() }.is_ok()
}

/// Sleep (not hibernate), letting apps finish what they are doing.
pub fn sleep() -> bool {
    // SAFETY: plain flags.
    unsafe { SetSuspendState(false, false, false) }
}

pub fn restart() -> bool {
    shutdown_exe(&["/r", "/t", "0"])
}

pub fn shut_down() -> bool {
    shutdown_exe(&["/s", "/t", "0"])
}

pub fn sign_out() -> bool {
    shutdown_exe(&["/l"])
}

/// Battery facts from a power-setting notification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Battery {
    pub on_charger: Option<bool>,
    pub percent: Option<u8>,
}

/// True when the machine runs on a battery at all.
pub fn has_battery() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: fills a local struct.
    unsafe { GetSystemPowerStatus(&mut s) }.is_ok() && s.BatteryFlag != 128 && s.BatteryFlag != 255
}

/// Windows' battery saver (energy saver) is on: things that move only for show
/// should rest.
pub fn saver_on() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: fills a local struct.
    unsafe { GetSystemPowerStatus(&mut s) }.is_ok() && saver(s.SystemStatusFlag)
}

/// What `SystemStatusFlag` says: 1, battery saver is on; 0, it's off.
fn saver(flag: u8) -> bool {
    flag & 1 == 1
}

/// What the battery is doing, from Windows' battery report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Charge {
    pub percent: u8,
    pub on_charger: bool,
    /// Taking charge now (on the charger and full, or held at a limit, it isn't).
    pub charging: bool,
    /// Seconds until it's full at the rate it's charging, when Windows says the rate.
    pub to_full: Option<u64>,
}

/// The seconds until full: what's missing over the rate it comes in at.
pub fn seconds_to_full(rate_mw: i32, remaining_mwh: i32, full_mwh: i32) -> Option<u64> {
    if rate_mw <= 0 || full_mwh <= 0 || remaining_mwh >= full_mwh {
        return None;
    }
    Some(((full_mwh - remaining_mwh.max(0)) as u64 * 3600).div_ceil(rate_mw as u64))
}

/// The battery as Windows reports it now (all batteries as one), or None
/// without one.
pub fn charge() -> Option<Charge> {
    use windows::Devices::Power::Battery;
    use windows::System::Power::BatteryStatus;
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let report = Battery::AggregateBattery().ok()?.GetReport().ok()?;
    let status = report.Status().ok()?;
    if status == BatteryStatus::NotPresent {
        return None;
    }
    let number = |r: windows::core::Result<windows::Foundation::IReference<i32>>| r.ok().and_then(|v| v.Value().ok());
    let (full, remaining) = (number(report.FullChargeCapacityInMilliwattHours()), number(report.RemainingCapacityInMilliwattHours()));
    let rate = number(report.ChargeRateInMilliwatts());
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: fills a local struct.
    let windows_says = unsafe { GetSystemPowerStatus(&mut s) }.is_ok();
    let percent = match (full, remaining) {
        (Some(f), Some(r)) if f > 0 => ((r as f64 / f as f64) * 100.0).round().clamp(0.0, 100.0) as u8,
        _ if windows_says && s.BatteryLifePercent <= 100 => s.BatteryLifePercent,
        _ => return None,
    };
    let charging = status == BatteryStatus::Charging;
    Some(Charge {
        percent,
        on_charger: charging || (windows_says && s.ACLineStatus == 1),
        charging,
        to_full: if charging { seconds_to_full(rate.unwrap_or(0), remaining.unwrap_or(0), full.unwrap_or(0)) } else { None },
    })
}

/// The seconds a battery is good for at the rate it's being used, when
/// Windows says (not on the charger, and not soon after leaving it).
pub fn seconds_left() -> Option<u64> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: fills a local struct.
    unsafe { GetSystemPowerStatus(&mut s) }.is_ok().then_some(s.BatteryLifeTime).filter(|t| *t != u32::MAX).map(u64::from)
}

/// Asks Windows to tell `hwnd` (WM_POWERBROADCAST) about the charger, the
/// battery level and battery saver as they change.
pub fn listen(hwnd: isize) {
    use windows::Win32::System::Power::RegisterPowerSettingNotification;
    use windows::Win32::System::SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING, GUID_POWER_SAVING_STATUS};
    use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE;
    for guid in [GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING, GUID_POWER_SAVING_STATUS] {
        // SAFETY: registers our own window for notifications Windows sends to it.
        unsafe {
            let _ = RegisterPowerSettingNotification(windows::Win32::Foundation::HANDLE(hwnd as *mut _), &guid, DEVICE_NOTIFY_WINDOW_HANDLE);
        }
    }
}

/// Reads a PBT_POWERSETTINGCHANGE message's data.
pub fn battery_event(lparam: isize) -> Battery {
    use windows::Win32::System::Power::POWERBROADCAST_SETTING;
    use windows::Win32::System::SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING};
    // SAFETY: Windows passes a valid setting block with this message.
    let Some(setting) = (unsafe { (lparam as *const POWERBROADCAST_SETTING).as_ref() }) else { return Battery::default() };
    // SAFETY: the data field holds `DataLength` bytes (a DWORD for these settings).
    let value = unsafe { std::ptr::read_unaligned(setting.Data.as_ptr() as *const u32) };
    if setting.PowerSetting == GUID_ACDC_POWER_SOURCE {
        Battery { on_charger: Some(value == 0), percent: None }
    } else if setting.PowerSetting == GUID_BATTERY_PERCENTAGE_REMAINING {
        Battery { on_charger: None, percent: Some(value.min(100) as u8) }
    } else {
        Battery::default()
    }
}
/// Has `hwnd` told when the display goes off, dims or comes on
/// (`WM_POWERBROADCAST`, read with [`display_event`]), and when the session
/// locks or unlocks (`WM_WTSSESSION_CHANGE`).
pub fn watch_display_and_session(hwnd: isize) {
    use windows::Win32::Foundation::{HANDLE, HWND};
    use windows::Win32::System::Power::RegisterPowerSettingNotification;
    use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
    use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
    use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE;
    // SAFETY: registrations for our own window; they end when it does.
    unsafe {
        let _ = RegisterPowerSettingNotification(HANDLE(hwnd as *mut _), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
        let _ = WTSRegisterSessionNotification(HWND(hwnd as *mut _), NOTIFY_FOR_THIS_SESSION);
    }
}

/// From a `PBT_POWERSETTINGCHANGE`'s setting block: whether the display is
/// on (dimmed counts as on), when the block is about the display.
pub fn display_event(lparam: isize) -> Option<bool> {
    use windows::Win32::System::Power::POWERBROADCAST_SETTING;
    use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
    // SAFETY: Windows passes a valid setting block with this message.
    let setting = unsafe { (lparam as *const POWERBROADCAST_SETTING).as_ref() }?;
    if setting.PowerSetting != GUID_CONSOLE_DISPLAY_STATE {
        return None;
    }
    // SAFETY: the data field holds a DWORD for this setting.
    let value = unsafe { std::ptr::read_unaligned(setting.Data.as_ptr() as *const u32) };
    Some(value != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_comes_when_what_is_missing_has_come_in() {
        // 14,060 mWh missing at 28,120 mW: half an hour.
        assert_eq!(seconds_to_full(28_120, 79_700, 93_760), Some(1800));
        assert_eq!(seconds_to_full(0, 79_700, 93_760), None, "no rate, no time");
        assert_eq!(seconds_to_full(-5_000, 79_700, 93_760), None, "draining");
        assert_eq!(seconds_to_full(10_000, 93_760, 93_760), None, "already full");
    }

    #[test]
    fn battery_saver_is_the_status_flags_first_bit() {
        assert!(saver(1));
        assert!(!saver(0));
        // Only that bit: the rest of the byte is kept for later.
        assert!(!saver(2));
        assert!(saver(3));
    }

    /// What this PC's battery says (run by hand: cargo test -p nightsky-win battery_now -- --ignored --nocapture).
    #[test]
    #[ignore]
    fn battery_now() {
        println!("{:?}", charge());
    }
}
