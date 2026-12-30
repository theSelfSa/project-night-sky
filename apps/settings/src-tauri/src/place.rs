//! Where the window was left: a small file with the other things kept per PC.
//! It comes back at the next start, unless that spot is no longer on a screen.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{PhysicalPosition, PhysicalSize, WebviewWindow, Window};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Place {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    #[serde(default)]
    maximized: bool,
}

/// A screen, as (left, top, width, height).
type Screen = (i32, i32, u32, u32);

/// How much of the title bar has to land on a screen, to grab it by.
const GRIP: (i32, i32) = (160, 30);

impl Place {
    fn on_a_screen(&self, screens: &[Screen]) -> bool {
        screens.iter().any(|&(left, top, width, height)| {
            let (right, bottom) = (left.saturating_add_unsigned(width), top.saturating_add_unsigned(height));
            let window_right = self.x.saturating_add_unsigned(self.width);
            self.y >= top && self.y + GRIP.1 <= bottom && self.x + GRIP.0 <= right && window_right - GRIP.0 >= left
        })
    }
}

/// `size` made to fit a screen's `room`: it may have been left on a bigger one.
fn fits(size: (u32, u32), room: (u32, u32)) -> (u32, u32) {
    (size.0.min(room.0), size.1.min(room.1))
}

fn file() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Project Night Sky").join("window.json"))
}

fn read() -> Option<Place> {
    serde_json::from_str(&std::fs::read_to_string(file()?).ok()?).ok()
}

/// Puts the window back, before it's shown.
pub fn restore(window: &WebviewWindow) {
    let Some(place) = read() else { return };
    let screens: Vec<Screen> = window.available_monitors().unwrap_or_default().iter().map(|m| (m.position().x, m.position().y, m.size().width, m.size().height)).collect();
    if !place.on_a_screen(&screens) {
        return;
    }
    let _ = window.set_position(PhysicalPosition::new(place.x, place.y));
    let (mut width, mut height) = (place.width, place.height);
    if let Some(screen) = window.current_monitor().ok().flatten() {
        let room = screen.work_area().size;
        (width, height) = fits((width, height), (room.width, room.height));
    }
    let _ = window.set_size(PhysicalSize::new(width, height));
    if place.maximized {
        let _ = window.maximize();
    }
}

/// Keeps where the window is. Minimised it's off every screen, and maximised
/// its own size stays what it was before.
pub fn remember(window: &Window) {
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    let maximized = window.is_maximized().unwrap_or(false);
    let place = match (read(), window.outer_position(), window.inner_size()) {
        (Some(before), _, _) if maximized => Place { maximized, ..before },
        (_, Ok(at), Ok(size)) => Place { x: at.x, y: at.y, width: size.width, height: size.height, maximized },
        _ => return,
    };
    let (Some(file), Ok(text)) = (file(), serde_json::to_string(&place)) else { return };
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, text);
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: Screen = (0, 0, 2560, 1440);
    const LEFT_OF_IT: Screen = (-1920, 200, 1920, 1080);

    fn at(x: i32, y: i32) -> Place {
        Place { x, y, width: 1200, height: 780, maximized: false }
    }

    #[test]
    fn a_window_on_a_screen_comes_back() {
        assert!(at(100, 100).on_a_screen(&[WIDE]));
        assert!(at(-1500, 300).on_a_screen(&[WIDE, LEFT_OF_IT]));
    }

    #[test]
    fn a_window_on_a_screen_that_left_stays_centred() {
        assert!(!at(-1500, 300).on_a_screen(&[WIDE]));
        assert!(!at(100, 2000).on_a_screen(&[WIDE]));
        assert!(!at(100, 100).on_a_screen(&[]));
    }

    #[test]
    fn a_title_bar_out_of_reach_doesnt_count() {
        assert!(!at(2500, 100).on_a_screen(&[WIDE]));
        assert!(!at(100, -40).on_a_screen(&[WIDE]));
    }

    #[test]
    fn one_left_on_a_bigger_screen_is_made_to_fit() {
        assert_eq!(fits((1800, 1170), (1920, 1008)), (1800, 1008));
        assert_eq!(fits((1200, 780), (2560, 1552)), (1200, 780));
    }

    #[test]
    fn the_file_reads_back() {
        let text = serde_json::to_string(&at(5, 6)).unwrap();
        assert_eq!(serde_json::from_str::<Place>(&text).unwrap(), at(5, 6));
        assert!(!serde_json::from_str::<Place>(r#"{"x":1,"y":2,"width":3,"height":4}"#).unwrap().maximized);
    }
}
