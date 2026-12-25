//! How the window was left, in a small file, and the theme, which the
//! background app writes beside it.

use std::path::PathBuf;

use nightsky_paint::Look;
use nightsky_win::files::{LOOK_FILE, folder};
use serde_json::{Value, json};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

use crate::common::Habits;
use crate::folder::{By, Sort};
use crate::place::View;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Left {
    /// Where the window was, in pixels, when it filled no screen.
    pub at: Option<[i32; 4]>,
    pub zoomed: bool,
    pub habits: Habits,
}

impl Left {
    fn write(&self) -> Value {
        json!({ "at": self.at, "zoomed": self.zoomed, "view": self.habits.view.number(), "sort": self.habits.sort.by.word(), "down": self.habits.sort.down })
    }

    fn read(v: &Value) -> Left {
        let at = v["at"].as_array().filter(|a| a.len() == 4).map(|a| [0, 1, 2, 3].map(|i| a[i].as_i64().unwrap_or(0) as i32));
        Left {
            at: at.filter(|a| a[2] - a[0] >= 200 && a[3] - a[1] >= 150),
            zoomed: v["zoomed"].as_bool().unwrap_or(false),
            habits: Habits { view: View::read(v["view"].as_u64().unwrap_or(0)), sort: Sort { by: By::read(v["sort"].as_str().unwrap_or_default()), down: v["down"].as_bool().unwrap_or(false) }, hidden: false },
        }
    }
}

fn file(name: &str) -> Option<PathBuf> {
    // A test's window neither knows nor changes yours.
    crate::bounds::boxed().is_none().then(|| folder().join(name))
}

fn json_in(name: &str) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(file(name)?).ok()?).ok()
}

pub fn load() -> Left {
    let mut left = json_in("state.json").map_or_else(Left::default, |v| Left::read(&v));
    left.habits.hidden = crate::bounds::boxed().is_none() && explorer_shows_hidden();
    left
}

pub fn save(left: &Left) {
    if let Some(f) = file("state.json") {
        let _ = std::fs::create_dir_all(folder());
        // Whole or not at all.
        let new = f.with_extension("new");
        if std::fs::write(&new, left.write().to_string()).is_ok() {
            let _ = std::fs::rename(&new, &f);
        }
    }
}

/// The theme as it is now; as it was before, where nothing says.
pub fn look(look: &mut Look) {
    if let Some(v) = json_in(LOOK_FILE) {
        look.read(&v);
    }
}

/// Whether hidden files show in Explorer: they do the same here.
fn explorer_shows_hidden() -> bool {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: reads one number into our own.
    let read = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"), w!("Hidden"), RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size)) };
    read.is_ok() && value == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_read_as_it_was_left() {
        let l = Left { at: Some([10, 20, 900, 700]), zoomed: true, habits: Habits { view: View::Grid(2), sort: Sort { by: By::Size, down: true }, hidden: false } };
        assert_eq!(Left::read(&l.write()), l);
        assert_eq!(Left::read(&json!({})), Left::default());
        assert_eq!(Left::read(&json!({ "at": [0, 0, 5, 5], "view": 77 })).at, None, "too small to be found again");
    }
}
