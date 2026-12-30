//! Whether the PC is online and how, and news when that changes, from
//! Windows' own connectivity events (no polling).

use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation, NetworkStatusChangedEventHandler};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Online {
    pub connected: bool,
    /// "wifi", "ethernet", "other" or "none".
    pub kind: &'static str,
}

/// The connection Windows uses for the internet now.
pub fn now() -> Online {
    let none = Online { connected: false, kind: "none" };
    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else { return none };
    let level = profile.GetNetworkConnectivityLevel().unwrap_or(NetworkConnectivityLevel::None);
    let connected = level == NetworkConnectivityLevel::InternetAccess || level == NetworkConnectivityLevel::ConstrainedInternetAccess;
    let kind = if profile.IsWlanConnectionProfile().unwrap_or(false) {
        "wifi"
    } else {
        // IANA interface type 6 is Ethernet.
        match profile.NetworkAdapter().and_then(|a| a.IanaInterfaceType()) {
            Ok(6) => "ethernet",
            _ => "other",
        }
    };
    if level == NetworkConnectivityLevel::None { none } else { Online { connected, kind } }
}

/// The Wi-Fi network in use and its signal (0 to 100), as Windows' connections
/// name it. Native Wifi says nothing while Windows' Location is off.
pub fn wifi() -> Option<(String, u32)> {
    let profile = NetworkInformation::GetInternetConnectionProfile().ok()?;
    if !profile.IsWlanConnectionProfile().unwrap_or(false) {
        return None;
    }
    let bars = profile.GetSignalBars().and_then(|b| b.Value()).unwrap_or(5);
    Some((profile.ProfileName().ok()?.to_string(), u32::from(bars.min(5)) * 20)).filter(|(name, _)| !name.is_empty())
}

/// Calls back on Windows' thread whenever the connection changes; stops when dropped.
pub struct Watch {
    token: i64,
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = NetworkInformation::RemoveNetworkStatusChanged(self.token);
    }
}

pub fn watch(changed: impl Fn(Online) + Send + Sync + 'static) -> Option<Watch> {
    let handler = NetworkStatusChangedEventHandler::new(move |_| {
        changed(now());
        Ok(())
    });
    NetworkInformation::NetworkStatusChanged(&handler).ok().map(|token| Watch { token })
}
