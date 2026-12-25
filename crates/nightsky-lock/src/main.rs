//! Project Night Sky's lock screen: a window above Windows' own.
//!
//! `start <SID>` is SYSTEM's, run by the scheduled task when Windows locks. It
//! starts `show` as the user, which draws what the background app prepared.
//! `try` shows a design on the desktop, for Settings.
#![windows_subsystem = "windows"]

use std::time::Instant;

mod ear;
mod flow;
mod pane;
mod session;
mod shield;
mod show;
mod start;
mod watchdog;

use nightsky_lock::note;
use show::Where;

/// Beside the program, in Program Files: only SYSTEM and administrators write.
const START_LOG: &str = "start.log";

fn begin(user: &str) -> u32 {
    let Ok(me) = std::env::current_exe() else { return 1 };
    if let Some(folder) = me.parent() {
        note::to(folder.join(START_LOG));
    }
    match start::start(&me, user) {
        Ok(window) => {
            note::note(&format!("started the window, process {}", window.id));
            // It writes its own log, unless it can't even find where.
            if let Some(code) = window.ended() {
                note::note(&format!("it ended at once: {}", if code == show::NOWHERE { "it found nothing prepared".into() } else { format!("code {code:X}") }));
            }
            0
        }
        Err(why) => {
            note::note(&why);
            1
        }
    }
}

fn main() {
    let born = Instant::now();
    if !shield::up() {
        std::process::exit(1);
    }
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let code = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["start", user] => begin(user),
        ["show"] => show::from_prepared(Where::Lock, born),
        ["try"] => show::from_prepared(Where::Try, born),
        // For looking at while building it, from any folder: a small window, as
        // `try` is, or as when it's locked.
        #[cfg(debug_assertions)]
        [how @ ("small" | "full" | "stage"), folder] => {
            let folder = std::path::Path::new(folder);
            let on = match how {
                "small" => Where::Small,
                "stage" => Where::Stage,
                _ => Where::Try,
            };
            show::show(on, folder, &folder.join(nightsky_lock::place::SEEN), born)
        }
        _ => 2,
    };
    std::process::exit(code as i32);
}
