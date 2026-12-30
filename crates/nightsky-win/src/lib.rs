//! Windows actions for Project Night Sky. Each module is a thin, direct wrapper over one
//! Win32 area; none keeps threads or timers of its own.

#![cfg(windows)]
// A check's `explorer.exe` hands the folder over to Explorer and ends.
#![cfg_attr(test, allow(clippy::zombie_processes))]

pub mod admin_keys;
pub mod alt_tab;
pub mod app_pointers;
pub mod apps;
pub mod audio;
pub mod awake;
pub mod audio_link;
pub mod audio_log;
pub mod bt_audio;
pub mod bluetooth;
pub mod calls;
pub mod clipboard;
pub mod credential;
pub mod desktop_layer;
pub mod desktops;
pub mod dock;
pub mod drag_out;
pub mod drop;
pub mod drop_menu;
pub mod effects;
pub mod brightness;
pub mod corner;
pub mod files;
pub mod focus;
pub mod hide;
pub mod hold;
pub mod hotkeys;
pub mod http;
pub mod idle;
pub mod image;
pub mod input;
pub mod keyboard;
pub mod layouts;
pub mod locale;
pub mod look;
pub mod loopback;
pub mod media;
pub mod mouse;
pub mod network;
pub mod pointers;
pub mod pop_out;
pub mod power;
pub mod privacy;
pub mod process;
pub mod programs;
pub mod protect;
pub mod quick;
pub mod registry;
pub mod selection;
pub mod shell;
pub mod shell_start;
pub mod stats;
pub mod system;
pub mod task;
pub mod steam;
pub mod thumbs;
pub mod tray;
pub mod volume_watch;
pub mod picture;
pub mod pip;
pub mod wall_io;
pub mod wallpaper;
pub mod video;
pub mod when;
pub mod win_drag;
pub mod window;
pub mod window_motion;
pub mod window_move;
pub mod window_tools;
pub mod windhawk;
pub mod zones;
