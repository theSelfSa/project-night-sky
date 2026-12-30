//! Keeping the window in front on top, making it see-through, its live picture in a
//! corner, and ending its program: `window:top`, `window:opacity:±N`,
//! `window:pip` and `window:end`.

use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use nightsky_engine::WindowOp;
use nightsky_win::window_tools::{self as tools, LEAST, No};

use super::App;
use crate::island::Show;
use crate::log;

/// How long the ask before a program is ended waits for the second press.
const END_ASK: Duration = Duration::from_secs(6);
/// A second press comes at least this long after the first: a key held down
/// repeats sooner, and never ends anything.
const END_APART: Duration = Duration::from_millis(700);

#[derive(Default)]
pub(super) struct WindowTools {
    /// Where changes to a window's look go: the window's own app answers
    /// them, in its own time.
    looks: Option<Sender<(isize, u8)>>,
    /// The window last turned see-through, and how much of it shows.
    level: Option<(isize, u8)>,
    ending: Option<Ending>,
    /// What a turn just set, for the island.
    pub(super) said: Option<String>,
}

/// A program asked about, and when its key was last pressed.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ending {
    pid: u32,
    asked: Instant,
    pressed: Instant,
}

/// Whether a press ends `pid` now; if not, it has asked (again).
fn ends(ending: &mut Option<Ending>, pid: u32, now: Instant) -> bool {
    match ending {
        Some(e) if e.pid == pid && now.saturating_duration_since(e.asked) < END_ASK => {
            let apart = now.saturating_duration_since(e.pressed) >= END_APART;
            e.pressed = now;
            if apart {
                *ending = None;
            }
            apart
        }
        _ => {
            *ending = Some(Ending { pid, asked: now, pressed: now });
            false
        }
    }
}

fn stepped(level: u8, by: i8) -> u8 {
    (i32::from(level) + i32::from(by)).clamp(i32::from(LEAST), 100) as u8
}

impl App {
    /// None: not one of these, `arrange` does it.
    pub(super) fn window_tool(&mut self, op: WindowOp) -> Option<Result<Option<f32>, String>> {
        if !matches!(op, WindowOp::Top | WindowOp::Opacity(_) | WindowOp::End | WindowOp::Pip | WindowOp::All) {
            return None;
        }
        if op == WindowOp::All {
            return Some(self.overview().map(|()| None));
        }
        // Its window is in front, or nothing is: the picture goes away.
        let front = nightsky_win::window::front();
        if op == WindowOp::Pip && nightsky_win::pip::showing().is_some_and(|s| front.is_none_or(|f| f == s)) {
            nightsky_win::pip::close();
            return Some(Ok(None));
        }
        let Some(front) = front else { return Some(Err(No::Gone.words().into())) };
        let hwnd = tools::behind_ghost(front);
        if op != WindowOp::End && nightsky_win::window::process_id(hwnd) == std::process::id() {
            return Some(Err("That's part of Project Night Sky".into()));
        }
        let done = match op {
            WindowOp::Top => self.toggle_top(hwnd),
            WindowOp::Pip => self.picture_in_picture(hwnd),
            WindowOp::All => unreachable!("done above: it needs no window in front"),
            WindowOp::Opacity(by) => self.step_opacity(hwnd, by),
            _ => self.end_front(hwnd),
        };
        Some(done.map(|()| None))
    }

    fn toggle_top(&mut self, hwnd: isize) -> Result<(), String> {
        let on = !tools::on_top(hwnd);
        let accent = super::island_options(self.engine.config()).looks.all().accent;
        tools::keep_on_top(hwnd, on, accent).map_err(|no| no.words().to_string())?;
        self.island.show(Show::Did { icon: "window".into(), label: if on { "Stays on top" } else { "No longer on top" }.into() });
        Ok(())
    }

    /// Win and drag: on as the setting has it, and never while paused.
    pub(super) fn sync_win_drag(&self) {
        let on = self.engine.config().motion.win_drag && !self.paused();
        if on != nightsky_win::win_drag::on() {
            nightsky_win::win_drag::set(on.then(|| self.fly.drags()));
            nightsky_win::alt_tab::set_drag(on);
        }
    }

    fn picture_in_picture(&mut self, hwnd: isize) -> Result<(), String> {
        let options = super::island_options(self.engine.config());
        nightsky_win::pip::show(hwnd, options.looks.all().accent, options.calm)
    }

    fn step_opacity(&mut self, hwnd: isize, by: i8) -> Result<(), String> {
        let level = match self.window_tools.level {
            Some((h, l)) if h == hwnd => l,
            _ => tools::opacity(hwnd),
        };
        let to = stepped(level, by);
        self.window_tools.level = Some((hwnd, to));
        self.actions.adjust_value = Some(format!("{to}%"));
        if self.engine.adjusting().is_none() {
            self.window_tools.said = Some(format!("{to}%"));
            self.island.show(Show::Did { icon: "window".into(), label: format!("Shows {to}%") });
        }
        let island = self.island.clone();
        let looks = self.window_tools.looks.get_or_insert_with(|| {
            let (tx, rx) = channel::<(isize, u8)>();
            let _ = std::thread::Builder::new().name("nightsky-see-through".into()).spawn(move || {
                let mut refused = 0;
                while let Ok(mut next) = rx.recv() {
                    // A fast turn: only where it got to, for each window.
                    while let Ok(newer) = rx.try_recv() {
                        if newer.0 != next.0 {
                            let _ = tools::set_opacity(next.0, next.1);
                        }
                        next = newer;
                    }
                    match tools::set_opacity(next.0, next.1) {
                        Ok(_) => refused = 0,
                        // Said once, not at every notch.
                        Err(no) if refused != next.0 => {
                            refused = next.0;
                            island.show(Show::Failed { label: "See-through".into(), reason: no.words().into() });
                        }
                        Err(_) => {}
                    }
                }
            });
            tx
        });
        looks.send((hwnd, to)).map_err(|_| "It didn't answer".to_string())
    }

    /// Ends the program of the window in front, after asking: the same press
    /// again ends it.
    fn end_front(&mut self, hwnd: isize) -> Result<(), String> {
        let pid = nightsky_win::window::process_id(hwnd);
        let path = nightsky_win::focus::path_of(pid);
        let exe = path.as_deref().and_then(|p| p.rsplit('\\').next()).unwrap_or_default().to_string();
        tools::may_end(pid, &exe)?;
        if tools::critical(pid) {
            return Err("Windows stops without it".into());
        }
        let name = self.named(path.as_deref(), &exe);
        if !ends(&mut self.window_tools.ending, pid, Instant::now()) {
            self.island.show(Show::Notice {
                icon: "warning".into(),
                title: format!("End {name}?"),
                text: format!("Press it again within {} seconds. Anything unsaved is lost", END_ASK.as_secs()),
            });
            return Ok(());
        }
        nightsky_win::process::end(pid)?;
        log::info(format!("ended {exe} (pid {pid})"));
        self.island.show(Show::Did { icon: "close".into(), label: format!("Ended {name}") });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_ends_on_a_second_press_of_its_own_and_never_on_a_held_key() {
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let mut e = None;
        assert!(!ends(&mut e, 7, at(0)), "asks first");
        assert!(ends(&mut e, 7, at(900)));
        assert_eq!(e, None);
        assert!(!ends(&mut e, 7, at(1000)), "opened again: asks again");
        // Held: the repeats come every 30 ms after half a second.
        let mut e = None;
        ends(&mut e, 7, at(0));
        for ms in (500..4000).step_by(30) {
            assert!(!ends(&mut e, 7, at(ms)), "{ms}");
        }
        // Another program in front, or too late: it asks about that one.
        let mut e = None;
        ends(&mut e, 7, at(0));
        assert!(!ends(&mut e, 8, at(1000)) && !ends(&mut e, 7, at(2000)));
        assert!(!ends(&mut e, 7, at(2000 + END_ASK.as_millis() as u64)));
    }

    #[test]
    fn a_window_never_goes_out_of_sight() {
        assert_eq!((stepped(100, -10), stepped(100, 10), stepped(25, -10), stepped(20, -1)), (90, 100, LEAST, LEAST));
    }
}
