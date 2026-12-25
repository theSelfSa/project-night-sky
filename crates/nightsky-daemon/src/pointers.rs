//! The mouse pointers in the theme's colours. Painting a new set takes a moment,
//! so it happens away from the message loop, which only says what's wanted. The
//! private pointers apps carry follow the same switch, set by set.

use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};

use nightsky_theme::Theme;
use nightsky_theme::pointer::{self, Role, shape};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::{log, paths};

enum Job {
    Show(Arc<Theme>),
    Windows,
}

pub struct Pointers {
    jobs: Sender<Job>,
    /// The set on screen; `None` while Windows' own pointers are.
    shown: Option<String>,
    /// The theme last asked for, to put back again without working it out.
    theme: Option<Arc<Theme>>,
    /// The last set didn't go on: it's still to do.
    failed: Arc<AtomicBool>,
    /// Asked once what to show.
    told: bool,
    /// Puts Windows' pointers back if Project Night Sky stops unexpectedly.
    guard: Option<Child>,
}

/// Every role's result, or the first that failed.
fn all_of<T, E>(load: impl FnMut(Role) -> Result<T, E>) -> Result<Vec<(Role, T)>, (Role, E)> {
    let mut load = load;
    Role::SYSTEM.into_iter().map(|role| load(role).map(|loaded| (role, loaded)).map_err(|e| (role, e))).collect()
}

/// The pointers of a set that stand in for apps' private ones.
fn private_ones(dir: &Path) -> Vec<(Role, PathBuf)> {
    shape::roles().into_iter().map(|role| (role, dir.join(role.file()))).collect()
}

/// Windows' own pointers are back, or about to be: nothing of ours stays up.
fn restore() {
    nightsky_win::app_pointers::stop();
    nightsky_win::pointers::restore();
}

/// A thread that gives way to everything else.
fn gently() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};
    // SAFETY: this thread's own priority.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
}

/// Puts a whole set on screen, or leaves Windows' own; never some of each. If
/// only the private pointers can't follow, the shared ones still stand.
fn show(theme: &Theme) -> Result<(), String> {
    let dir = pointer::set(theme, &paths::pointers_dir(), gently).map_err(|e| format!("couldn't paint them: {e}"))?;
    let set = all_of(|role| nightsky_win::pointers::Cursor::load(&dir.join(role.file()))).map_err(|(role, e)| {
        // A file Windows can't read won't get better: it's painted again next time.
        let _ = std::fs::remove_dir_all(&dir);
        format!("{}: {e}", role.name())
    })?;
    for (role, cursor) in set {
        let Some(id) = role.system_id() else { continue };
        if let Err(e) = cursor.set(id) {
            restore();
            return Err(format!("{}: {e}", role.name()));
        }
    }
    if let Err(e) = nightsky_win::app_pointers::start(&private_ones(&dir), log::info) {
        log::warn(format!("pointers: apps' own stay as they are: {e}"));
    }
    Ok(())
}

impl Pointers {
    /// `hwnd` hears `message` when Windows' pointer settings change.
    pub fn start(hwnd: isize, message: u32) -> Self {
        let _ = std::thread::Builder::new().name("pointer-settings".into()).stack_size(64 * 1024).spawn(move || {
            let Some(settings) = nightsky_win::pointers::Settings::open() else { return };
            while settings.wait() {
                // SAFETY: posting to a window this process owns.
                let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), message, WPARAM(0), LPARAM(0)) };
            }
        });
        let (jobs, inbox) = mpsc::channel();
        let failed = Arc::new(AtomicBool::new(false));
        let failing = failed.clone();
        let _ = std::thread::Builder::new().name("pointers".into()).spawn(move || {
            while let Ok(mut job) = inbox.recv() {
                // Only the last of a quick run of changes matters.
                while let Ok(newer) = inbox.try_recv() {
                    job = newer;
                }
                match job {
                    Job::Show(theme) => {
                        if let Err(e) = show(&theme) {
                            log::warn(format!("pointers: {e}"));
                            failing.store(true, Ordering::Release);
                        }
                    }
                    Job::Windows => restore(),
                }
            }
        });
        Self { jobs, shown: None, theme: None, failed, told: false, guard: None }
    }

    /// Shows `theme`'s pointers, or Windows' own when `on` is false. `again`
    /// puts them back even if the same set was showing: Windows has dropped
    /// them, or may have.
    pub fn sync(&mut self, theme: &Arc<Theme>, on: bool, again: bool) {
        self.theme = Some(theme.clone());
        if self.failed.swap(false, Ordering::AcqRel) {
            self.shown = None;
        }
        // An earlier run's guard stands aside for this one, so what it left is
        // for this one to clear.
        let first = !std::mem::replace(&mut self.told, true);
        if !on {
            if self.shown.take().is_some() || first {
                let _ = self.jobs.send(Job::Windows);
                if let Some(mut guard) = self.guard.take() {
                    let _ = guard.kill();
                    let _ = guard.wait();
                }
            }
            return;
        }
        let key = pointer::key(theme);
        if again || self.shown.as_ref() != Some(&key) {
            if self.guard.is_none() {
                self.guard = std::env::current_exe().ok().and_then(|exe| nightsky_win::process::spawn_beyond_job(std::process::Command::new(exe).arg("--guard-pointers").arg(std::process::id().to_string())).ok());
            }
            self.shown = Some(key);
            let _ = self.jobs.send(Job::Show(theme.clone()));
        }
    }

    /// Puts the last set back, for when Windows has dropped it or may have.
    pub fn again(&mut self, on: bool) {
        if let Some(theme) = self.theme.clone() {
            self.sync(&theme, on, true);
        }
    }

    /// Project Night Sky is stopping. The guard sees that and acts; without one it's done here.
    pub fn end(&mut self) {
        nightsky_win::app_pointers::stop();
        if self.shown.is_some() && self.guard.is_none() {
            nightsky_win::pointers::restore();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_role_that_fails_fails_the_set() {
        assert_eq!(all_of(|_| Ok::<_, ()>(1)).unwrap().len(), Role::SYSTEM.len());
        let result = all_of(|role| if role == Role::Link { Err("no") } else { Ok(role) });
        assert_eq!(result.err(), Some((Role::Link, "no")));
    }

    #[test]
    fn the_pointers_for_apps_come_from_the_set() {
        let set = private_ones(Path::new("set"));
        assert!(set.iter().any(|(role, _)| *role == Role::ColResize));
        assert!(set.iter().all(|(role, path)| !role.animated() && path.ends_with(role.file())));
    }
}
