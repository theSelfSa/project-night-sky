//! The hard rules no setting overrides: which processes the inside layer
//! never goes into, which apps are games (left alone by the outside layer
//! too), and the crash watch. Every check fails closed: what can't be read
//! is a no.
//!
//! The facts are read by [`crate::facts`]; deciding from them is here, free
//! of Windows calls, so each rule is a unit test.

use std::time::{Duration, Instant};

/// Never, by program name (lower case).
pub const DENY_NAMES: &[&str] = &[
    // System and shell processes.
    "system", "registry", "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe", "lsaiso.exe", "svchost.exe", "dwm.exe", "fontdrvhost.exe",
    "logonui.exe", "consent.exe", "userinit.exe", "sihost.exe", "ctfmon.exe", "audiodg.exe", "spoolsv.exe", "wudfhost.exe", "conhost.exe", "taskhostw.exe", "runtimebroker.exe",
    "explorer.exe", "shellhost.exe", "shellexperiencehost.exe", "startmenuexperiencehost.exe", "searchhost.exe", "textinputhost.exe", "lockapp.exe", "applicationframehost.exe",
    "securityhealthsystray.exe", "smartscreen.exe", "msmpeng.exe", "werfault.exe", "taskmgr.exe",
    // Project Night Sky's own.
    "nightskyd.exe", "nightsky.exe", "nightsky-settings.exe", "nightsky-keys.exe", "nightsky-live.exe", "nightsky-index.exe", "nightsky-look.exe", "nightsky-menu.exe", "nightsky-files.exe",
    // Browsers and web shells: they gain nothing, and Chromium's sandbox fights hooks.
    "chrome.exe", "msedge.exe", "firefox.exe", "zen.exe", "brave.exe", "opera.exe", "vivaldi.exe", "arc.exe", "librewolf.exe", "waterfox.exe", "floorp.exe", "msedgewebview2.exe",
    // Windhawk itself.
    "windhawk.exe",
];

/// Project Night Sky's own programs: never glassed, inside or out.
pub const NIGHTSKY_NAMES: &[&str] = &["nightskyd.exe", "nightsky.exe", "nightsky-settings.exe", "nightsky-keys.exe", "nightsky-live.exe", "nightsky-index.exe", "nightsky-look.exe", "nightsky-menu.exe", "nightsky-files.exe"];

pub use crate::shared::{ANTI_CHEAT as ANTI_CHEAT_MODULES, is_anti_cheat};

/// Game engines and stores: a process with one of these is a game.
pub const GAME_MODULES: &[&str] = &[
    "steam_api.dll", "steam_api64.dll", "gameoverlayrenderer.dll", "gameoverlayrenderer64.dll", "eossdk-win64-shipping.dll", "eossdk-win32-shipping.dll", "unityplayer.dll",
    "galaxy64.dll", "galaxy.dll", "uplay_r1_loader64.dll", "upc_r1_loader64.dll", "xgameruntime.dll",
];

/// Game library folders (lower case, anywhere in the program's path).
pub const GAME_FOLDERS: &[&str] = &[
    "\\steamapps\\", "\\epic games\\", "\\riot games\\", "\\riot vanguard\\", "\\gog galaxy\\games\\", "\\gog games\\", "\\ea games\\", "\\origin games\\", "\\electronic arts\\",
    "\\ubisoft game launcher\\games\\", "\\ubisoft\\", "\\battle.net\\", "\\blizzard entertainment\\", "\\xboxgames\\", "\\rockstar games\\", "\\amazon games\\library\\",
    "\\itch\\apps\\", "\\bethesda.net launcher\\games\\", "\\wargaming.net\\", "\\hoyoplay\\games\\",
];

/// UI stacks a GDI hook DLL does nothing for: they draw no GDI at all.
pub const SKIP_UI_MODULES: &[(&str, &str)] = &[
    ("microsoft.ui.xaml.dll", "WinUI"),
    ("windows.ui.xaml.dll", "UWP XAML"),
    ("libcef.dll", "Chromium (CEF)"),
    ("chrome_elf.dll", "Chromium"),
    ("msedge.dll", "Chromium (Edge)"),
    ("xul.dll", "Gecko"),
];

/// What's known of a process. None: it couldn't be read.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub pid: u32,
    /// Full path, empty if unread.
    pub exe: String,
    /// The program's file name, lower case.
    pub name: String,
    /// It could be opened at all.
    pub open: bool,
    pub session: Option<u32>,
    pub elevated: Option<bool>,
    pub integrity: Option<u32>,
    pub app_container: Option<bool>,
    pub protected: Option<bool>,
    /// A 32-bit process on 64-bit Windows.
    pub wow64: Option<bool>,
    /// Only Microsoft-signed DLLs may load.
    pub ms_signed_only: Option<bool>,
    /// Dynamic code is blocked (ACG): nothing can be patched.
    pub dyn_code_blocked: Option<bool>,
    /// Its modules' file names, lower case.
    pub modules: Option<Vec<String>>,
    /// An Electron or Chromium app's files lie beside the program.
    pub web_shell: bool,
}

/// Why an app counts as a game, if it does: its folder, an engine's or a
/// store's module, or an anti-cheat. The outside layer leaves games alone too.
pub fn game(f: &Facts) -> Option<String> {
    let low = f.exe.to_ascii_lowercase();
    if let Some(g) = GAME_FOLDERS.iter().find(|g| low.contains(*g)) {
        return Some(format!("a game folder ({})", g.trim_matches('\\')));
    }
    if low.ends_with("-win64-shipping.exe") || low.ends_with("-win32-shipping.exe") {
        return Some("an Unreal game".into());
    }
    let mods = f.modules.as_deref().unwrap_or_default();
    if let Some(m) = anti_cheat(mods) {
        return Some(format!("anti-cheat {m}"));
    }
    if let Some(m) = mods.iter().find(|m| GAME_MODULES.contains(&m.as_str())) {
        return Some(format!("a game module ({m})"));
    }
    None
}

/// The first anti-cheat module among these, if any.
pub fn anti_cheat(modules: &[String]) -> Option<&str> {
    modules.iter().find(|m| is_anti_cheat(m)).map(String::as_str)
}

/// Why the inside layer must never go into this process, or Ok. `mine` is
/// Project Night Sky's own integrity level; `turned_off` that the crash watch turned
/// the app off.
pub fn inside_verdict(f: &Facts, mine: u32, turned_off: bool) -> Result<(), String> {
    if !f.open {
        return Err("it can't be opened (protected, or another user's)".into());
    }
    if f.exe.is_empty() {
        return Err("its program can't be read".into());
    }
    if f.session.is_none_or(|s| s == 0) {
        return Err("a service (session 0)".into());
    }
    if DENY_NAMES.contains(&f.name.as_str()) {
        return Err(format!("never: {}", f.name));
    }
    match f.protected {
        Some(false) => {}
        Some(true) => return Err("a protected process".into()),
        None => return Err("its protection can't be read".into()),
    }
    match f.elevated {
        Some(false) => {}
        Some(true) => return Err("running as administrator".into()),
        None => return Err("its token can't be read (higher integrity, or another user's)".into()),
    }
    match f.integrity {
        Some(i) if i <= mine => {}
        Some(i) => return Err(format!("integrity {i:#x}, above Project Night Sky's {mine:#x}")),
        None => return Err("its integrity can't be read".into()),
    }
    if f.app_container != Some(false) {
        return Err("an AppContainer (UWP) app, or unreadable".into());
    }
    if f.wow64 != Some(false) {
        return Err("a 32-bit app (Project Night Sky's DLL is 64-bit only)".into());
    }
    if f.ms_signed_only != Some(false) {
        return Err("it loads only Microsoft-signed DLLs, or that can't be read".into());
    }
    if f.dyn_code_blocked != Some(false) {
        return Err("its code can't be patched (ACG), or that can't be read".into());
    }
    if let Some(g) = game(f) {
        return Err(format!("a game: {g}"));
    }
    let Some(mods) = &f.modules else { return Err("its modules can't be read".into()) };
    if f.web_shell {
        return Err("an Electron or Chromium app".into());
    }
    if let Some((_, what)) = SKIP_UI_MODULES.iter().find(|(m, _)| mods.iter().any(|x| x == m)) {
        return Err(format!("a {what} app: it draws nothing the DLL changes"));
    }
    if turned_off {
        return Err("it crashed twice soon after being glassed".into());
    }
    Ok(())
}

/// How soon after glassing a crash counts.
pub const CRASH_WINDOW: Duration = Duration::from_secs(30);
/// How many counted crashes turn an app's inside layer off.
pub const CRASHES_TO_OFF: usize = 2;

/// What an app's exit meant to the crash watch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// A normal exit, or a crash long after glassing.
    Fine,
    /// A crash soon after glassing: counted.
    Counted,
    /// The count reached [`CRASHES_TO_OFF`]: the app's inside layer is off.
    TurnedOff,
}

/// The crash watch: an app whose process ends on a crash (an NTSTATUS error
/// code) within [`CRASH_WINDOW`] of its windows being glassed from inside
/// counts one; two, and its inside layer is turned off.
#[derive(Clone, Debug, Default)]
pub struct Ledger {
    /// Each counted crash: program (lower case), exit code, when.
    pub crashes: Vec<(String, u32, Instant)>,
}

impl Ledger {
    pub fn note_exit(&mut self, exe: &str, code: u32, glassed_at: Instant, now: Instant) -> Exit {
        let crashed = code >= 0xC000_0000;
        if !crashed || now.saturating_duration_since(glassed_at) > CRASH_WINDOW {
            return Exit::Fine;
        }
        let exe = exe.to_ascii_lowercase();
        self.crashes.push((exe.clone(), code, now));
        if self.count(&exe) >= CRASHES_TO_OFF { Exit::TurnedOff } else { Exit::Counted }
    }

    pub fn count(&self, exe: &str) -> usize {
        self.crashes.iter().filter(|c| c.0.eq_ignore_ascii_case(exe)).count()
    }

    /// Forgets an app's crashes: it was allowed back.
    pub fn forget(&mut self, exe: &str) {
        self.crashes.retain(|c| !c.0.eq_ignore_ascii_case(exe));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plain classic app: everything readable, nothing in the way.
    fn plain() -> Facts {
        Facts {
            pid: 4242,
            exe: r"C:\Tools\Ledgerly\ledgerly.exe".into(),
            name: "ledgerly.exe".into(),
            open: true,
            session: Some(1),
            elevated: Some(false),
            integrity: Some(0x2000),
            app_container: Some(false),
            protected: Some(false),
            wow64: Some(false),
            ms_signed_only: Some(false),
            dyn_code_blocked: Some(false),
            modules: Some(vec!["ledgerly.exe".into(), "ntdll.dll".into(), "user32.dll".into(), "uxtheme.dll".into()]),
            web_shell: false,
        }
    }

    fn no(f: &Facts) -> String {
        inside_verdict(f, 0x2000, false).expect_err("must be denied")
    }

    #[test]
    fn a_plain_classic_app_may_be_glassed_from_inside() {
        assert_eq!(inside_verdict(&plain(), 0x2000, false), Ok(()));
    }

    #[test]
    fn everything_unreadable_is_a_no() {
        let mut f = plain();
        f.open = false;
        assert!(no(&f).contains("can't be opened"));
        for unread in [
            |f: &mut Facts| f.protected = None,
            |f: &mut Facts| f.elevated = None,
            |f: &mut Facts| f.integrity = None,
            |f: &mut Facts| f.app_container = None,
            |f: &mut Facts| f.wow64 = None,
            |f: &mut Facts| f.ms_signed_only = None,
            |f: &mut Facts| f.dyn_code_blocked = None,
            |f: &mut Facts| f.modules = None,
            |f: &mut Facts| f.session = None,
            |f: &mut Facts| f.exe.clear(),
        ] {
            let mut f = plain();
            unread(&mut f);
            assert!(inside_verdict(&f, 0x2000, false).is_err(), "{f:?}");
        }
    }

    #[test]
    fn system_admin_and_protected_processes_are_never_entered() {
        let mut f = plain();
        f.name = "dwm.exe".into();
        assert!(no(&f).contains("never"));
        let mut f = plain();
        f.elevated = Some(true);
        assert!(no(&f).contains("administrator"));
        let mut f = plain();
        f.protected = Some(true);
        assert!(no(&f).contains("protected"));
        let mut f = plain();
        f.integrity = Some(0x3000);
        assert!(no(&f).contains("above"));
        let mut f = plain();
        f.session = Some(0);
        assert!(no(&f).contains("service"));
        let mut f = plain();
        f.wow64 = Some(true);
        assert!(no(&f).contains("32-bit"));
        let mut f = plain();
        f.app_container = Some(true);
        assert!(no(&f).contains("AppContainer"));
        let mut f = plain();
        f.dyn_code_blocked = Some(true);
        assert!(no(&f).contains("ACG"));
        let mut f = plain();
        f.ms_signed_only = Some(true);
        assert!(no(&f).contains("Microsoft-signed"));
    }

    #[test]
    fn games_are_found_by_folder_engine_store_and_anti_cheat() {
        let mut f = plain();
        f.exe = r"D:\SteamLibrary\steamapps\common\Skyreach\skyreach.exe".into();
        assert_eq!(game(&f).as_deref(), Some("a game folder (steamapps)"));
        let mut f = plain();
        f.exe = r"C:\Games\Outpost\Binaries\Win64\Outpost-Win64-Shipping.exe".into();
        assert_eq!(game(&f).as_deref(), Some("an Unreal game"));
        let mut f = plain();
        f.modules.as_mut().unwrap().push("beclient_x64.dll".into());
        assert_eq!(game(&f).as_deref(), Some("anti-cheat beclient_x64.dll"));
        assert!(no(&f).contains("anti-cheat"));
        let mut f = plain();
        f.modules.as_mut().unwrap().push("unityplayer.dll".into());
        assert!(game(&f).unwrap().contains("unityplayer"));
        assert!(is_anti_cheat("EasyAntiCheat_x64.dll"));
        assert!(!is_anti_cheat("user32.dll"));
        assert_eq!(game(&plain()), None);
    }

    #[test]
    fn web_shells_and_xaml_apps_gain_nothing_and_are_left() {
        let mut f = plain();
        f.web_shell = true;
        assert!(no(&f).contains("Electron"));
        let mut f = plain();
        f.modules.as_mut().unwrap().push("microsoft.ui.xaml.dll".into());
        assert!(no(&f).contains("WinUI"));
        let mut f = plain();
        f.name = "chrome.exe".into();
        assert!(no(&f).contains("never"));
    }

    #[test]
    fn two_crashes_soon_after_glassing_turn_the_app_off() {
        let mut ledger = Ledger::default();
        let t = Instant::now();
        let exe = r"C:\Tools\Ledgerly\ledgerly.exe";
        assert_eq!(ledger.note_exit(exe, 0, t, t + Duration::from_secs(1)), Exit::Fine, "a normal exit");
        assert_eq!(ledger.note_exit(exe, 0xC000_0005, t, t + Duration::from_secs(31)), Exit::Fine, "too long after");
        assert_eq!(ledger.note_exit(exe, 0xC000_0005, t, t + Duration::from_secs(2)), Exit::Counted);
        assert_eq!(ledger.note_exit(&exe.to_uppercase(), 0xC000_0409, t, t + Duration::from_secs(5)), Exit::TurnedOff);
        assert_eq!(ledger.count(exe), 2);
        let mut f = plain();
        f.exe = exe.into();
        assert!(inside_verdict(&f, 0x2000, true).unwrap_err().contains("crashed twice"));
        ledger.forget(exe);
        assert_eq!(ledger.count(exe), 0);
    }
}
