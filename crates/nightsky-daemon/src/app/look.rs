//! Quick Look: Space on a file in Explorer or on the desktop shows what's
//! in it.
//!
//! The preview is a program of its own (`nightsky-look.exe`), as it opens
//! other people's files: nothing in one can touch the background app. It's
//! started as an Explorer window comes to the front, so it's ready by the
//! time Space is pressed, and ended a few minutes after the last one was
//! there. The keys come from the keyboard hook (`nightsky_win::look`).
//!
//! While a preview is open the dial is its too: a turn goes to the file
//! before or after, a pressed turn scrolls, the knob opens the file, and
//! the key that closes everything else closes it.

use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use nightsky_protocol::Control;
use nightsky_win::look::{self, TOGGLE};
use serde_json::{Value, json};

use super::{App, WM_APP_LOOK, island_options};
use crate::log;

/// The program ends this long after Explorer was last in front.
const LINGERS: Duration = Duration::from_secs(5 * 60);

enum Say {
    /// Explorer is in front.
    Near,
    /// The theme, which a new one is told first.
    Style(Value),
    Do(Value),
}

#[derive(Default)]
pub(super) struct QuickLook {
    /// To the thread that keeps the program: none while it's off.
    tell: Option<Sender<Say>>,
    /// Keys of the dial that went down for the preview: their coming up is its too.
    took: Vec<Control>,
}

/// What a control of the dial does to an open preview: what the program is
/// told, or Enter for Explorer. None leaves it to everything else.
#[derive(Clone, Debug, PartialEq)]
enum Does {
    Tell(Value),
    Open,
}

fn does(control: Control) -> Option<Does> {
    let step = |by: i32| Some(Does::Tell(json!({ "do": "step", "by": by })));
    let scroll = |by: i32| Some(Does::Tell(json!({ "do": "scroll", "by": by })));
    match control {
        Control::KnobLeft => step(-1),
        Control::KnobRight => step(1),
        Control::KnobPressLeft => scroll(-1),
        Control::KnobPressRight => scroll(1),
        Control::KnobPress => Some(Does::Open),
        Control::TopMiddle => Some(Does::Tell(json!({ "do": "close" }))),
        _ => None,
    }
}

fn exe() -> Option<PathBuf> {
    let p = std::env::current_exe().ok()?.with_file_name("nightsky-look.exe");
    p.is_file().then_some(p)
}

/// The theme as the preview wants it.
fn style(t: &nightsky_theme::Theme, calm: bool) -> Value {
    json!({
        "do": "style", "back": t.panel, "raise": t.raise, "line": t.line_strong, "edge": t.panel_edge, "ink": t.ink, "soft": t.soft, "dim": t.dim,
        "accent": t.accent, "signal": t.signal, "cool": t.cool, "good": t.good, "ui": t.font_ui, "mono": t.font_mono, "calm": calm,
    })
}

/// The program while it runs. Closing its input ends it.
struct Running {
    child: Child,
    input: ChildStdin,
}

impl Running {
    fn start(exe: &Path, style: &Value) -> Option<Running> {
        const NO_WINDOW: u32 = 0x0800_0000;
        let mut child = Command::new(exe).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(NO_WINDOW).spawn().map_err(|e| log::warn(format!("Quick Look didn't start: {e}"))).ok()?;
        let (input, output) = (child.stdin.take()?, child.stdout.take()?);
        let _ = std::thread::Builder::new().name("nightsky-look-hear".into()).spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Some(open) = opened(&line) {
                    look::set_open(open);
                }
            }
            // However it ended, nothing is open now: Esc is Explorer's again.
            look::set_open(false);
        });
        let mut r = Running { child, input };
        r.say(style).then_some(r)
    }

    fn say(&mut self, v: &Value) -> bool {
        writeln!(self.input, "{v}").and_then(|()| self.input.flush()).is_ok()
    }

    fn ended(&mut self) -> bool {
        self.child.try_wait().is_ok_and(|s| s.is_some())
    }
}

/// What a line from the program says: a preview is open, or not any more.
fn opened(line: &str) -> Option<bool> {
    match serde_json::from_str::<Value>(line).ok()?["said"].as_str()? {
        "open" => Some(true),
        "closed" => Some(false),
        _ => None,
    }
}

/// Keeps the program while Explorer is in use.
fn keep(exe: &Path, says: &Receiver<Say>) {
    let mut running: Option<Running> = None;
    let mut style = json!({ "do": "style" });
    loop {
        let said = if running.is_some() {
            match says.recv_timeout(LINGERS) {
                Err(RecvTimeoutError::Timeout) => {
                    if !look::explorer_in_front() {
                        running = None;
                    }
                    continue;
                }
                other => other.ok(),
            }
        } else {
            says.recv().ok()
        };
        // The app is going, or it was switched off: its input closes, and it ends.
        let Some(said) = said else { return };
        if running.as_mut().is_some_and(Running::ended) {
            running = None;
        }
        let line = match said {
            Say::Style(new) => {
                style = new;
                if running.is_some() { Some(&style) } else { None }.cloned()
            }
            Say::Near => {
                if running.is_none() {
                    running = Running::start(exe, &style);
                }
                None
            }
            Say::Do(what) => {
                if running.is_none() && what["do"] == "look" {
                    running = Running::start(exe, &style);
                }
                Some(what)
            }
        };
        if let Some(line) = line
            && running.as_mut().is_some_and(|r| !r.say(&line))
        {
            running = None;
        }
    }
}

impl App {
    /// Turns Quick Look on or off, to match the settings, and tells it the theme.
    pub(super) fn sync_look(&mut self) {
        let on = self.engine.config().quick_look.on && !self.paused();
        if on && self.look.tell.is_none() {
            self.look.tell = exe().and_then(|exe| {
                let (tell, says) = channel();
                std::thread::Builder::new().name("nightsky-look".into()).spawn(move || keep(&exe, &says)).ok()?;
                Some(tell)
            });
        }
        if !on {
            self.look.tell = None;
        }
        look::set(self.look.tell.is_some(), self.hwnd.0 as isize, WM_APP_LOOK);
        let options = island_options(self.engine.config());
        let style = style(options.looks.all(), options.calm);
        self.files_look(&style);
        self.look_say(Say::Style(style));
    }

    fn look_say(&self, what: Say) {
        if let Some(tell) = &self.look.tell {
            let _ = tell.send(what);
        }
    }

    /// Another window is in front: one of Explorer's has the preview ready.
    pub(super) fn look_near(&self) {
        if self.look.tell.is_some() && self.focus.front.class == "CabinetWClass" {
            self.look_say(Say::Near);
        }
    }

    /// A key meant for the preview.
    pub(super) fn on_look(&self, what: usize) {
        self.look_say(Say::Do(json!({ "do": if what == TOGGLE { "look" } else { "close" } })));
    }

    /// The dial with a preview open. True when it's taken.
    pub(super) fn look_hand(&mut self, control: Control, pressed: bool) -> bool {
        if !pressed {
            let took = self.look.took.iter().position(|c| *c == control);
            return took.map(|i| self.look.took.swap_remove(i)).is_some();
        }
        // A wheel of Project Night Sky's, or anything that has the dial, goes first.
        if !look::is_open() || self.engine.holds_dial() || self.nav.on() {
            return false;
        }
        let Some(does) = does(control) else { return false };
        match does {
            Does::Tell(what) => self.look_say(Say::Do(what)),
            // Enter opens the file, and the keyboard hook closes the preview.
            Does::Open => {
                if look::explorer_in_front() {
                    nightsky_win::input::combo(&[0x0D]);
                }
            }
        }
        if !control.is_rotation() {
            self.look.took.push(control);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dial_goes_through_the_files_and_down_the_page() {
        assert_eq!(does(Control::KnobRight), Some(Does::Tell(json!({ "do": "step", "by": 1 }))));
        assert_eq!(does(Control::KnobLeft), Some(Does::Tell(json!({ "do": "step", "by": -1 }))));
        assert_eq!(does(Control::KnobPressRight), Some(Does::Tell(json!({ "do": "scroll", "by": 1 }))));
        assert_eq!(does(Control::KnobPress), Some(Does::Open));
        assert_eq!(does(Control::TopMiddle), Some(Does::Tell(json!({ "do": "close" }))));
        // The wheels' keys stay the wheels'.
        assert_eq!(does(Control::SideLeftLower), None);
    }

    #[test]
    fn its_lines_say_whether_one_is_open() {
        assert_eq!(opened(r#"{"said":"open","ms":20}"#), Some(true));
        assert_eq!(opened(r#"{"said":"closed"}"#), Some(false));
        assert_eq!(opened("{}"), None);
        assert_eq!(opened("no"), None);
    }

    #[test]
    fn the_theme_is_sent_whole() {
        let t = crate::paths::theme(&nightsky_engine::Config::parse("").unwrap());
        let v = style(&t, true);
        for name in ["back", "raise", "line", "edge", "ink", "soft", "dim", "accent", "signal", "cool", "good"] {
            assert!(v[name].is_u64(), "{name}");
        }
        assert!(v["ui"].is_string() && v["mono"].is_string() && v["calm"] == true);
    }

    /// With the real program, built beforehand next to the tests. Nothing
    /// shows: it's started as for Explorer, told the theme, and let go.
    #[test]
    #[ignore = "starts nightsky-look.exe"]
    fn the_program_is_kept_while_its_wanted() {
        let exe = std::env::current_exe().unwrap().ancestors().nth(2).unwrap().join("nightsky-look.exe");
        let count = || String::from_utf8_lossy(&Command::new("tasklist").output().unwrap().stdout).matches("nightsky-look.exe").count();
        let before = count();
        let (tell, says) = channel();
        let keeper = std::thread::spawn(move || keep(&exe, &says));
        let pause = || std::thread::sleep(Duration::from_millis(900));
        tell.send(Say::Style(json!({ "do": "style", "calm": true }))).unwrap();
        pause();
        assert_eq!(count(), before, "not before Explorer is there");
        tell.send(Say::Near).unwrap();
        tell.send(Say::Near).unwrap();
        pause();
        assert_eq!(count(), before + 1);
        tell.send(Say::Do(json!({ "do": "close" }))).unwrap();
        pause();
        assert_eq!(count(), before + 1, "it stays for the next");
        drop(tell);
        keeper.join().unwrap();
        pause();
        assert_eq!(count(), before, "it ends with the app, or when it's switched off");
    }
}
