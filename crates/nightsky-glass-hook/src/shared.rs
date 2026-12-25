//! What Project Night Sky (`nightsky-glass`) and its hook DLL share: one small mapping
//! per app it's in, named after both processes, and a few names. Both sides
//! include this file, so they can't disagree.
#![allow(dead_code)]

use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64};

pub const MAGIC: u32 = 0x4348_474C;
/// Bumped whenever [`Shared`] changes.
pub const LAYOUT: u32 = 1;
/// The registered thread message that tells the hook proc to attach:
/// `wParam` is Project Night Sky's pid, `lParam` is [`MAGIC`].
pub const ATTACH_MESSAGE: &str = "NightSky.Glass.Attach";
/// The kill switch (manual reset): every DLL takes its hooks out and leaves.
pub const KILL_EVENT: &str = "Local\\NightSky.Glass.Kill";
/// The hook proc's export.
pub const HOOK_PROC: &str = "nightsky_glass_hook";

pub fn mapping_name(nightsky: u32, target: u32) -> String {
    format!("Local\\NightSky.Glass.Map.{nightsky}.{target}")
}
pub fn wake_name(nightsky: u32, target: u32) -> String {
    format!("Local\\NightSky.Glass.Wake.{nightsky}.{target}")
}

pub const ST_NONE: u32 = 0;
pub const ST_ATTACHING: u32 = 1;
pub const ST_HOOKED: u32 = 2;
pub const ST_OFF: u32 = 3;
/// Hooks out, calls drained, leaving through FreeLibraryAndExitThread.
pub const ST_UNLOADING: u32 = 4;
/// Hooks out, but calls never drained: it stays loaded, doing nothing.
pub const ST_STAYED: u32 = 5;
pub const ST_FAILED: u32 = 9;

pub const WANT_OFF: u32 = 1;
pub const WANT_ON: u32 = 2;
pub const WANT_UNLOAD: u32 = 4;
/// The windows in [`Shared::roots`] changed: redraw them.
pub const WANT_REDRAW: u32 = 8;

/// Text drawn with its own alpha, so it stays solid on glass.
pub const R_TEXT: u32 = 1;
/// Themed parts (buttons, tabs, panes) drawn see-through.
pub const R_THEME: u32 = 2;
/// Classic backgrounds cleared to glass; other plain fills drawn opaque.
pub const R_FILL: u32 = 4;
/// Windows' classic colours dark, for this app only.
pub const R_DARK: u32 = 8;
/// The app's own changes to its backdrop, dark title and frame are kept off
/// its glassed windows.
pub const R_KEEP: u32 = 16;
pub const R_ALL: u32 = R_TEXT | R_THEME | R_FILL | R_DARK | R_KEEP;

/// Why it left.
pub const LEFT_KILL: u32 = 1;
pub const LEFT_ASKED: u32 = 2;
pub const LEFT_NIGHTSKY_GONE: u32 = 3;
/// An anti-cheat module loaded after it came in.
pub const LEFT_ANTI_CHEAT: u32 = 4;

/// Anti-cheat modules: with any of these loaded, a process is a protected
/// game. Project Night Sky checks for them before it comes in, and the DLL leaves at
/// once if one loads after. File names, matched case-insensitively.
pub const ANTI_CHEAT: &[&str] = &[
    "easyanticheat.dll", "easyanticheat_x64.dll", "easyanticheat_x86.dll", "easyanticheat_eos.dll", // Easy Anti-Cheat
    "beclient.dll", "beclient_x64.dll", "beclient_x86.dll", // BattlEye
    "npggnt.des", "npggnt64.des", "gamemon.des", "gamemon64.des", // nProtect GameGuard
    "x3.xem", "xcorona.xem", "xcorona_x64.xem", // XIGNCODE3
    "pbcl.dll", "pbag.dll", "pbsv.dll", // PunkBuster
    "ehsvc.dll", // AhnLab HackShield
    "ace-base64.dll", "ace-base.dll", "ace-ats64.dll", // Tencent ACE
    "equ8.dll", // EQU8
    "mhypbase.dll", // miHoYo
    "vgk.dll", "vgc.dll", // Riot Vanguard (the folder rule catches it too)
    "faceitclient.dll", // FACEIT
];

/// Whether a module's file name is an anti-cheat's.
pub fn is_anti_cheat(file: &str) -> bool {
    ANTI_CHEAT.iter().any(|a| a.eq_ignore_ascii_case(file))
}

/// How many of the app's windows can be glassed from inside at once.
pub const ROOTS: usize = 32;

#[repr(C)]
pub struct Shared {
    pub magic: u32,
    pub layout: u32,
    pub injector_pid: u32,
    pub target_pid: u32,
    pub state: AtomicU32,
    /// Why it failed: 1 no worker thread, 2 no handles, 3 hooks didn't go in.
    pub error: AtomicU32,
    pub want: AtomicU32,
    /// [`R_TEXT`] and the rest.
    pub recipes: AtomicU32,
    /// The top-level windows the recipes apply to (0: a free place).
    pub roots: [AtomicU64; ROOTS],
    pub ui_tid: AtomicU32,
    pub calls: AtomicU64,
    pub calls_off_ui: AtomicU64,
    pub recipe_text: AtomicU64,
    pub recipe_theme: AtomicU64,
    pub recipe_fill: AtomicU64,
    pub recipe_dark: AtomicU64,
    pub recipe_keep: AtomicU64,
    /// QPC ticks spent in the text and theme recipes.
    pub recipe_ticks: AtomicU64,
    pub inflight: AtomicI64,
    pub max_inflight: AtomicI64,
    pub panics: AtomicU32,
    /// QPC stamps.
    pub t_attach: AtomicU64,
    pub t_hooked: AtomicU64,
    pub t_kill_seen: AtomicU64,
    pub t_off: AtomicU64,
    pub t_drained: AtomicU64,
    pub left: AtomicU32,
    /// The anti-cheat module that made it leave: UTF-16, 0-ended.
    pub late_module: [AtomicU32; 32],
}

impl Shared {
    /// The late module's name, as the DLL wrote it.
    pub fn late_module(&self) -> String {
        let units: Vec<u16> = self.late_module.iter().flat_map(|w| {
            let v = w.load(std::sync::atomic::Ordering::SeqCst);
            [(v & 0xFFFF) as u16, (v >> 16) as u16]
        }).take_while(|&u| u != 0).collect();
        String::from_utf16_lossy(&units)
    }
}
