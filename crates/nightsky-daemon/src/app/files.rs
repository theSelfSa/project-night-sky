//! Night Sky Files (`nightsky-files.exe`): the program is opened from here, told
//! the theme, and handed the dial while one of its windows is in front.
//! Nothing else is taken: folders and Win+E stay Explorer's.

use std::path::{Path, PathBuf};

use nightsky_protocol::Control;
use nightsky_win::files::{self, Dial};
use serde_json::Value;

use super::App;
use crate::log;

#[derive(Default)]
pub(super) struct Files {
    /// The theme as it was last told.
    look: Option<String>,
    /// Keys of the dial that went down for it: their coming up is its too.
    took: Vec<Control>,
}

/// What a control does in a window of files. None leaves it to everything else.
fn does(control: Control) -> Option<Dial> {
    Some(match control {
        Control::KnobLeft => Dial::Left,
        Control::KnobRight => Dial::Right,
        Control::KnobPressLeft => Dial::Smaller,
        Control::KnobPressRight => Dial::Larger,
        Control::KnobPress => Dial::Press,
        Control::TopMiddle => Dial::Up,
        _ => return None,
    })
}

fn exe() -> Option<PathBuf> {
    let p = std::env::current_exe().ok()?.with_file_name(files::EXE);
    p.is_file().then_some(p)
}

/// Writes the theme where the program reads it, whole or not at all.
fn write(folder: &Path, look: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let (file, new) = (folder.join(files::LOOK_FILE), folder.join("look.new"));
    std::fs::write(&new, look)?;
    std::fs::rename(&new, &file)
}

impl App {
    /// Tells it the theme when that's another than last time.
    pub(super) fn files_look(&mut self, style: &Value) {
        let look = style.to_string();
        if self.files.look.as_ref() == Some(&look) || exe().is_none() {
            return;
        }
        match write(&files::folder(), &look) {
            Ok(()) => files::look_changed(),
            Err(e) => log::warn(format!("Files wasn't told the theme: {e}")),
        }
        self.files.look = Some(look);
    }

    /// Opens a window on `path`, or with `select` on the folder it's in with
    /// it selected; without one, where the program starts.
    pub(super) fn files_open(&self, path: Option<&str>, select: bool) -> Result<(), String> {
        let exe = exe().ok_or("Night Sky Files isn't there")?;
        super::start::let_go();
        let path = path.unwrap_or_default().to_string();
        // One that hangs is given up on after a while: not on this thread.
        let asked = std::thread::Builder::new().name("nightsky-files".into()).spawn(move || {
            if files::ask(files::HOST, Path::new(&path), select) {
                return;
            }
            let mut c = std::process::Command::new(exe);
            if select {
                c.arg("--select");
            }
            if !path.is_empty() {
                c.arg(&path);
            }
            if let Err(e) = c.spawn() {
                log::warn(format!("Night Sky Files didn't start: {e}"));
            }
        });
        asked.map(|_| ()).map_err(|e| e.to_string())
    }

    /// The dial with one of its windows in front. True when it's taken.
    pub(super) fn files_hand(&mut self, control: Control, pressed: bool) -> bool {
        if !pressed {
            let took = self.files.took.iter().position(|c| *c == control);
            return took.map(|i| self.files.took.swap_remove(i)).is_some();
        }
        // A wheel of Project Night Sky's, or anything that has the dial, goes first.
        if self.focus.front.class != files::CLASS || self.paused() || self.engine.holds_dial() || self.nav.on() {
            return false;
        }
        let Some(what) = does(control) else { return false };
        files::dial(self.focus.front.window, what);
        if !control.is_rotation() {
            self.files.took.push(control);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dial_moves_opens_and_goes_up() {
        assert_eq!(does(Control::KnobRight), Some(Dial::Right));
        assert_eq!(does(Control::KnobPress), Some(Dial::Press));
        assert_eq!(does(Control::KnobPressLeft), Some(Dial::Smaller));
        assert_eq!(does(Control::TopMiddle), Some(Dial::Up));
        // The wheels' keys stay the wheels'.
        assert_eq!(does(Control::SideLeftLower), None);
    }

    #[test]
    fn the_theme_is_written_whole() {
        let dir = std::env::temp_dir().join(format!("nightsky-files-look-{}", std::process::id()));
        write(&dir, "{\"ink\":1}").unwrap();
        write(&dir, "{\"ink\":2}").unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(files::LOOK_FILE)).unwrap(), "{\"ink\":2}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
