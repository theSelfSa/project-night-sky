//! One thread for actions that can stall, so the dial and everything else on
//! the UI thread never wait for them: opening programs, the recycle bin, the
//! desktop picture and the rings that have to look through folders. It's a
//! single-threaded COM apartment with a message loop of its own, which is what
//! the shell asks of a caller, and it reports back by message.

use std::sync::{Arc, Mutex};
use std::sync::mpsc::{Receiver, SendError, Sender, channel};
use std::time::Duration;

use nightsky_engine::{Action, LaunchSettings, ListEntry};
use nightsky_win::clipboard::{self, Copied};
use nightsky_win::{focus, shell};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, TranslateMessage, WM_APP};

use super::effects::action_name;
use super::{App, WM_APP_WORK, locked, post_to_app};
use crate::island::{Art, Show};
use crate::{launch, log};

/// Tells the thread there's a job.
const JOB: u32 = WM_APP + 1;

/// What was finished, for the UI thread.
static DONE: Mutex<Vec<Done>> = Mutex::new(Vec::new());

/// How to tell the island about an action. With nothing to go on, a failure
/// only reaches the log.
#[derive(Default)]
pub(super) struct Said {
    /// The (label, icon) a key's action goes by once it worked.
    did: Option<(String, String)>,
    /// What to call it if it fails.
    label: Option<String>,
}

impl Said {
    pub(super) fn naming(did: Option<(String, String)>, action: &Action) -> Self {
        let label = did.as_ref().map_or_else(|| action_name(action).to_string(), |(label, _)| label.clone());
        Self { did, label: Some(label) }
    }

    fn outcome(self, ok: bool, reason: impl FnOnce() -> String) -> Option<Done> {
        if ok {
            return self.did.map(|(label, icon)| Done::Did { icon, label });
        }
        let reason = reason();
        match self.label {
            Some(label) => Some(Done::Failed { label, reason }),
            None => {
                log::warn(reason);
                None
            }
        }
    }
}

pub(super) enum Job {
    /// A program, file, folder or address, with its arguments.
    Open { target: String, args: Option<String>, said: Said },
    /// Brings an open window of an app to the front, or opens it.
    Launch { target: String, said: Said },
    EmptyBin,
    /// This picture, changed to through the wall thread.
    /// `at`: where on the screen the change starts (the dock asked for it).
    /// `pressed`: when it was asked for.
    Wallpaper { path: String, said: Said, wall: crate::wall::Wall, at: Option<(f32, f32)>, pressed: std::time::Instant },
    /// What a rotating ring holds. Only the last one asked for opens.
    /// `dock`: the dock's apps, for an Apps ring you haven't filled yourself.
    List { id: u64, name: String, title: String, launch: LaunchSettings, dock: Vec<nightsky_engine::Launcher> },
    /// What was just copied: `show` it on the island, `keep` it for the
    /// clipboard panel.
    Clipboard { show: bool, keep: bool },
    /// A copy back on the clipboard, and into the window it's for.
    Paste { whole: Arc<clipboard::whole::Whole>, id: u64, plain: bool, to: isize },
    /// The copies kept on the disk.
    Copies(super::copies::Disk),
}

pub(super) enum Done {
    Did { icon: String, label: String },
    Failed { label: String, reason: String },
    List { id: u64, name: String, title: String, entries: Vec<ListEntry> },
    /// What's shown of a copy, and all of it to keep.
    Copied { shown: Option<(String, Option<Arc<Art>>)>, copy: Option<Box<super::copies::Copy>> },
    CopiesRead(Vec<super::copies::Copy>),
}

impl Job {
    pub(super) fn run(self) -> Option<Done> {
        match self {
            Job::Open { target, args, said } => {
                let ok = shell::open_with(&target, args.as_deref());
                said.outcome(ok, || format!("Couldn't open {target}"))
            }
            Job::Launch { target, said } => {
                let ok = match focus::app_window(&target) {
                    Some(window) => focus::bring_forward(window),
                    None => shell::open(&target),
                };
                said.outcome(ok, || format!("Couldn't open {target}"))
            }
            Job::EmptyBin => {
                let label = match shell::recycle_bin_items() {
                    Some(0) => "The recycle bin is empty".to_string(),
                    items => {
                        let ok = shell::empty_recycle_bin();
                        log::info(format!("recycle bin emptied: {ok}"));
                        match items {
                            Some(n) if ok => format!("Recycle bin emptied · {n} item{}", if n == 1 { "" } else { "s" }),
                            _ if ok => "Recycle bin emptied".to_string(),
                            _ => "The recycle bin could not be emptied".to_string(),
                        }
                    }
                };
                Some(Done::Did { icon: "bin".into(), label })
            }
            Job::Wallpaper { path, said, wall, at, pressed } => {
                // Outside the picker every change is a quick one: shorter, and
                // a run of them sets only where it rests.
                wall.change_at(crate::wall::Change { path, taker: crate::wall::machine::Taker::Desktop, quick: true, at, effect: None, screens: None }, pressed);
                said.outcome(true, String::new)
            }
            Job::List { id, name, title, launch, dock } => {
                let entries = match name.as_str() {
                    "apps" => launch::apps(&launch, &dock),
                    "games" => launch::games(&launch),
                    _ => Vec::new(),
                };
                Some(Done::List { id, name, title, entries })
            }
            Job::Clipboard { show, keep } => {
                // One Project Night Sky put back itself is no news.
                let clipboard::whole::Taken::New { shown, whole, from } = clipboard::whole::take(keep)? else { return None };
                let shown = show.then(|| match shown {
                    Copied::Text(text) => (text, None),
                    Copied::Image(dib) => {
                        let decoded = clipboard::bmp_of(&dib).filter(|_| clipboard::whole::fits(clipboard::whole::dib_size(&dib))).and_then(|bmp| nightsky_win::image::decode(&bmp, 96));
                        let image = decoded.map(|(pixels, width, height)| Arc::new(Art { pixels, width, height }));
                        ("Picture".to_string(), image)
                    }
                });
                Some(Done::Copied { shown, copy: whole.map(|w| Box::new(super::copies::Copy::new(w, from))) })
            }
            Job::Paste { whole, id, plain, to } => {
                super::board::paste(&whole, id, plain, to, |how| {
                    report(match how {
                        super::board::Pasted::Yes => None,
                        super::board::Pasted::Copied => Some(Done::Did { icon: "copy".into(), label: "Copied: paste it with Ctrl+V".into() }),
                        super::board::Pasted::Busy => Some(Done::Failed { label: "Paste".into(), reason: "The clipboard is busy".into() }),
                    });
                });
                None
            }
            Job::Copies(disk) => disk.run(&super::copies::folder()).map(Done::CopiesRead),
        }
    }
}

/// What the wall thread says: a picture that wouldn't open reaches the
/// island like any action that failed.
pub(super) fn wall_said(says: crate::wall::Says) {
    if let crate::wall::Says::Failed { why, .. } = &says {
        report(Some(Done::Failed { label: "Wallpaper".into(), reason: why.clone() }));
    }
    super::channel::enqueue_wall(says);
}

/// Hands the result to the UI thread.
pub(super) fn report(done: Option<Done>) {
    if let Some(done) = done {
        DONE.lock().unwrap_or_else(|p| p.into_inner()).push(done);
        post_to_app(WM_APP_WORK);
    }
}

fn run(inbox: Receiver<Job>, ready: Sender<u32>) {
    // SAFETY: COM for this thread, and a look at its messages, which makes it
    // a queue that can be posted to.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let _ = ready.send(GetCurrentThreadId());
        drop(ready);
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == JOB && msg.hwnd.is_invalid() {
                while let Ok(job) = inbox.try_recv() {
                    report(job.run());
                }
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// The way to the thread.
pub(super) struct Work {
    jobs: Sender<Job>,
    thread: u32,
}

impl Work {
    pub(super) fn start() -> Self {
        let (jobs, inbox) = channel();
        let (ready, started) = channel();
        if let Err(e) = std::thread::Builder::new().name("nightsky-actions".into()).spawn(move || run(inbox, ready)) {
            log::warn(format!("no actions worker, so slow actions run in place: {e}"));
        }
        Self { jobs, thread: started.recv_timeout(Duration::from_secs(1)).unwrap_or(0) }
    }

    pub(super) fn send(&self, job: Job) {
        if self.thread == 0 {
            return report(job.run());
        }
        match self.jobs.send(job) {
            // SAFETY: a message to the worker; if the queue is full, the next job picks this one up.
            Ok(()) => drop(unsafe { PostThreadMessageW(self.thread, JOB, WPARAM(0), LPARAM(0)) }),
            Err(SendError(job)) => report(job.run()),
        }
    }
}

impl App {
    /// What the worker finished.
    pub(super) fn on_work(&mut self) {
        let finished = std::mem::take(&mut *DONE.lock().unwrap_or_else(|p| p.into_inner()));
        for done in finished {
            self.finished(done);
        }
    }

    pub(super) fn finished(&mut self, done: Done) {
        match done {
            Done::Did { icon, label } => self.island.show(Show::Did { icon, label }),
            Done::Failed { label, reason } => self.island.show(Show::Failed { label, reason }),
            Done::List { id, name, title, entries } if id == self.actions.list_asked && self.dial_free() => self.show_list(&name, &title, entries),
            Done::List { .. } => {}
            Done::Copied { shown, copy } => {
                if let Some((text, image)) = shown {
                    self.island.show(Show::Clipboard { text, image });
                }
                if let Some(copy) = copy {
                    self.copied(*copy);
                }
            }
            Done::CopiesRead(kept) => self.copies_loaded(kept),
        }
    }

    /// Nothing else took over the dial while the worker was looking.
    fn dial_free(&self) -> bool {
        ring_may_open(Taken { typing: self.engine.typing_open(), wheel: self.engine.wheel_open(), nav: self.nav.on(), paused: self.paused(), locked: locked() })
    }
}

/// What can have the dial when a ring comes back from the worker.
#[derive(Clone, Copy, Default)]
struct Taken {
    typing: bool,
    wheel: bool,
    nav: bool,
    paused: bool,
    locked: bool,
}

fn ring_may_open(taken: Taken) -> bool {
    let Taken { typing, wheel, nav, paused, locked } = taken;
    !(typing || wheel || nav || paused || locked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_opens_only_on_a_dial_nothing_else_took() {
        assert!(ring_may_open(Taken::default()));
        for taken in [
            Taken { typing: true, ..Taken::default() },
            Taken { wheel: true, ..Taken::default() },
            Taken { nav: true, ..Taken::default() },
            Taken { paused: true, ..Taken::default() },
            Taken { locked: true, ..Taken::default() },
        ] {
            assert!(!ring_may_open(taken));
        }
    }

    fn said(with_did: bool, label: Option<&str>) -> Said {
        Said { did: with_did.then(|| ("Saved".to_string(), "check".to_string())), label: label.map(str::to_string) }
    }

    #[test]
    fn a_worked_action_is_named_only_if_a_key_named_it() {
        assert!(matches!(said(true, Some("Open")).outcome(true, String::new), Some(Done::Did { label, .. }) if label == "Saved"));
        assert!(said(false, Some("Open")).outcome(true, String::new).is_none());
    }

    #[test]
    fn a_failure_reaches_the_island_when_it_has_a_name() {
        let done = said(false, Some("Open")).outcome(false, || "No".to_string());
        assert!(matches!(done, Some(Done::Failed { label, reason }) if label == "Open" && reason == "No"));
        assert!(said(false, None).outcome(false, || "Quiet".to_string()).is_none());
    }
}
