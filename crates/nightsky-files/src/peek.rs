//! Space shows what's in a file: Quick Look's own program, run for this
//! window, as for Explorer. It's told which file and where it is, and never
//! takes the keyboard.

use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

use nightsky_paint::Look;
use serde_json::{Value, json};

use crate::common::{Event, Post};

pub struct Peek {
    child: Child,
    input: ChildStdin,
    pub id: u32,
}

/// The theme as Quick Look is told it.
fn style(l: &Look) -> Value {
    json!({
        "do": "style", "back": l.back, "raise": l.raise, "line": l.line, "edge": l.edge, "ink": l.ink, "soft": l.soft, "dim": l.dim,
        "accent": l.accent, "signal": l.signal, "cool": l.cool, "good": l.good, "ui": l.ui, "mono": l.mono, "calm": l.calm,
    })
}

/// Beside this program, where it's installed.
fn exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.with_file_name("nightsky-look.exe");
    exe.is_file().then_some(exe)
}

impl Peek {
    pub fn start(look: &Look, post: &Post) -> Option<Peek> {
        const NO_WINDOW: u32 = 0x0800_0000;
        let mut child = Command::new(exe()?).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(NO_WINDOW).spawn().ok()?;
        let (input, output) = (child.stdin.take()?, child.stdout.take()?);
        let (post, id) = (post.clone(), child.id());
        let _ = std::thread::Builder::new().name("nightsky-files-peek".into()).spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                crate::tell::pass(&line);
            }
            // However it ended, nothing shows now.
            post.send(Event::PeekGone(id));
        });
        let mut p = Peek { child, input, id };
        p.say(&style(look)).then_some(p)
    }

    fn say(&mut self, v: &Value) -> bool {
        writeln!(self.input, "{v}").and_then(|()| self.input.flush()).is_ok()
    }

    /// False when it isn't there any more.
    pub fn show(&mut self, path: &Path, name: &str, folder: bool, at: [i32; 4]) -> bool {
        self.say(&json!({ "do": "show", "path": path.to_string_lossy(), "name": name, "folder": folder, "at": at }))
    }

    pub fn close(&mut self, at: Option<[i32; 4]>) {
        self.say(&json!({ "do": "close", "at": at }));
    }

    pub fn set_look(&mut self, look: &Look) {
        self.say(&style(look));
    }
}

impl Drop for Peek {
    fn drop(&mut self) {
        // It ends by itself when its input closes; this one was ours to start.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
