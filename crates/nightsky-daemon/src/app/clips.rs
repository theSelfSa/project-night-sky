//! Start's clipboard history: Windows' last few copied texts, read on a worker
//! as Start opens, and only while the switch ("Show clipboard history in
//! Start") is on. Off, the history is never read. Only how a read went is
//! logged, never what was copied. Pins are kept in memory only: Windows'
//! history has no pin to give them.

use nightsky_win::clipboard::history::{Item, Status};

/// The texts shown, pins first.
pub(super) const SHOWN: usize = 5;

/// What reads the history: Windows' own, or a made-up one in tests.
pub(super) type Reader = fn(usize) -> (Status, Vec<Item>);

/// The history as last read, and what was pinned.
#[derive(Default)]
pub(super) struct Clips {
    items: Vec<Item>,
    pinned: Vec<Item>,
    /// How the last read went, as last logged: a read logs only a change.
    said: Option<Status>,
}

impl Clips {
    /// Start opened. With the switch `on`, `read` runs on a worker and its
    /// answer goes to `done` (for the UI thread); off, nothing is read and
    /// what was kept is forgotten. The worker, for a test to wait on.
    pub(super) fn open(&mut self, on: bool, read: Reader, done: fn(Status, Vec<Item>)) -> Option<std::thread::JoinHandle<()>> {
        if !on {
            self.forget();
            return None;
        }
        std::thread::Builder::new()
            .name("nightsky-clipboard-history".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                let (status, items) = read(SHOWN);
                done(status, items);
            })
            .ok()
    }

    /// A read came back: its texts, unless it failed (then none). The
    /// status, when it's new, for the log.
    pub(super) fn took(&mut self, status: Status, items: Vec<Item>) -> Option<Status> {
        self.items = if status == Status::Success { items } else { Vec::new() };
        (self.said.replace(status) != Some(status)).then_some(status)
    }

    /// The switch went off: nothing is kept.
    pub(super) fn forget(&mut self) {
        self.items.clear();
        self.pinned.clear();
        self.said = None;
    }

    /// What Start shows: the pins, then the newest, each once, at most [`SHOWN`].
    pub(super) fn list(&self) -> Vec<(&Item, bool)> {
        let pins = self.pinned.iter().map(|i| (i, true));
        let rest = self.items.iter().filter(|i| !self.pinned.iter().any(|p| p.id == i.id)).map(|i| (i, false));
        pins.chain(rest).take(SHOWN).collect()
    }

    /// The text kept as `id`.
    pub(super) fn get(&self, id: &str) -> Option<&Item> {
        self.pinned.iter().chain(&self.items).find(|i| i.id == id)
    }

    /// Pins `id` at the top, or lets it go if it was pinned; true when it's pinned now.
    pub(super) fn pin(&mut self, id: &str) -> bool {
        if let Some(at) = self.pinned.iter().position(|p| p.id == id) {
            self.pinned.remove(at);
            return false;
        }
        let Some(item) = self.items.iter().find(|i| i.id == id).cloned() else { return false };
        self.pinned.insert(0, item);
        self.pinned.truncate(SHOWN);
        true
    }
}

/// A copied text as one line: its spaces and line breaks run together.
pub(super) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Made-up texts, never the real history.
    fn made_up(n: usize) -> Vec<Item> {
        (0..n).map(|k| Item { id: format!("sample-{k}"), text: format!("Made-up copy {k}") }).collect()
    }

    static READS: AtomicUsize = AtomicUsize::new(0);

    fn counting(most: usize) -> (Status, Vec<Item>) {
        READS.fetch_add(1, Ordering::SeqCst);
        (Status::Success, made_up(most))
    }

    fn ignore(_: Status, _: Vec<Item>) {}

    // Off, the history is never read, and what was kept goes; on, it's read
    // once each time Start opens.
    #[test]
    fn off_means_never_read() {
        let mut c = Clips::default();
        c.took(Status::Success, made_up(2));
        let before = READS.load(Ordering::SeqCst);
        for _ in 0..3 {
            assert!(c.open(false, counting, ignore).is_none());
        }
        assert_eq!(READS.load(Ordering::SeqCst), before, "nothing read with the switch off");
        assert!(c.list().is_empty(), "and nothing kept");
        c.open(true, counting, ignore).expect("a worker").join().unwrap();
        assert_eq!(READS.load(Ordering::SeqCst), before + 1, "read once with it on");
    }

    // Only a read that worked shows texts; the status is logged when it
    // changes, and only the status.
    #[test]
    fn the_status_decides_what_shows_and_is_said_once() {
        let mut c = Clips::default();
        assert_eq!(c.took(Status::Success, made_up(7)), Some(Status::Success));
        assert_eq!(c.list().len(), SHOWN, "at most five");
        assert_eq!(c.took(Status::Success, made_up(2)), None, "the same status isn't said again");
        for status in [Status::AccessDenied, Status::Disabled, Status::Failed] {
            assert_eq!(c.took(status, made_up(3)), Some(status));
            assert!(c.list().is_empty(), "{status:?} shows nothing");
        }
    }

    // A pin stays at the top, in memory, until it's let go.
    #[test]
    fn a_pin_stays_first_until_let_go() {
        let mut c = Clips::default();
        c.took(Status::Success, made_up(3));
        assert!(c.pin("sample-2"));
        let ids = |c: &Clips| c.list().iter().map(|(i, p)| (i.id.clone(), *p)).collect::<Vec<_>>();
        assert_eq!(ids(&c), [("sample-2".into(), true), ("sample-0".into(), false), ("sample-1".into(), false)]);
        // Read again without it: it stays.
        c.took(Status::Success, made_up(1));
        assert_eq!(ids(&c), [("sample-2".into(), true), ("sample-0".into(), false)]);
        assert_eq!(c.get("sample-2").map(|i| i.text.as_str()), Some("Made-up copy 2"));
        assert!(!c.pin("sample-2"), "pressed again, it's let go");
        assert_eq!(ids(&c), [("sample-0".into(), false)]);
        assert!(!c.pin("sample-9"), "only what's there can be pinned");
    }

    #[test]
    fn a_copy_reads_as_one_line() {
        assert_eq!(one_line("  made-up\r\n  words\there "), "made-up words here");
    }
}
