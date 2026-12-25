//! A connected-mode session with the dial.
//!
//! Three small threads per session: one waits on the read (no polling), one
//! keeps the 1 s heartbeat, and one does every write, so that nobody who sends
//! a command waits for the radio. Dropping the session hands the dial back to
//! its stored shortcuts, so the dial never stays dead after Project Night Sky stops.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use std::{fmt, io, mem, ptr};

use nightsky_protocol::{Challenge, Command, Message, REPORT_LEN, decode_report, encode_report};
use windows_sys::Win32::Foundation::{ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, ERROR_TIMEOUT, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject};

use crate::hid::{self, OwnedHandle};

/// Quick in tests, which wait for beats.
const HEARTBEAT_EVERY_MS: u32 = if cfg!(test) { 5 } else { 1000 };
const UNLOCK_TIMEOUT: Duration = Duration::from_secs(2);
/// How many commands can wait for the radio. Normally there's one at most.
const MOST_WAITING: usize = 16;
/// How long the radio gets to take one report. Past this it counts as failed.
const WRITE_LIMIT: Duration = if cfg!(test) { Duration::from_millis(150) } else { Duration::from_secs(3) };
/// How long Windows gets to give back a write it was told to drop.
const CANCEL_LIMIT: Duration = Duration::from_secs(1);
/// How long a session that's going waits for the writer: what it was on, then
/// the hand-back. After this the writer is left to finish alone.
const LAST_WRITES_LIMIT: Duration = Duration::from_millis((WRITE_LIMIT.as_millis() + CANCEL_LIMIT.as_millis()) as u64 * 2);

/// Something the session reports to its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialEvent {
    Message(Message),
    /// A heartbeat couldn't be sent, the first of a run of failures.
    HeartbeatFailed(i32),
    /// Another command couldn't be sent.
    WriteFailed(i32),
    /// The dial went away (sleep, power off, out of range). Connect again later.
    Disconnected,
}

#[derive(Debug)]
pub enum Error {
    /// The dial is not connected to Windows right now.
    NotFound,
    /// The dial did not answer the handshake, or answered wrongly.
    UnlockFailed,
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("dial not connected"),
            Self::UnlockFailed => f.write_str("dial did not finish the handshake"),
            Self::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// What waits for the radio, in order.
#[derive(Default)]
struct Outbox {
    waiting: VecDeque<Command>,
    /// Nothing more goes in: the session is ending.
    closed: bool,
}

impl Outbox {
    /// False once the session is ending. A hand-back is the last thing a
    /// session sends, so it closes the box: no heartbeat can slip in behind it.
    fn push(&mut self, command: Command) -> bool {
        if self.closed {
            return false;
        }
        match (self.waiting.back_mut(), command) {
            // Only the last strength matters, and a beat waiting is a beat.
            (Some(last @ Command::SetMotorStrength(_)), Command::SetMotorStrength(_)) => *last = command,
            (Some(Command::Heartbeat { online: true }), Command::Heartbeat { online: true }) => {}
            _ => {
                if self.waiting.len() >= MOST_WAITING {
                    self.waiting.pop_front();
                }
                self.waiting.push_back(command);
            }
        }
        self.closed = command == Command::Heartbeat { online: false };
        true
    }

    /// A write just timed out with the session ending: nothing but the last of
    /// what's left, the hand-back, is worth another wait.
    fn only_the_last(&mut self) {
        if self.closed {
            let last = self.waiting.pop_back();
            self.waiting.clear();
            self.waiting.extend(last);
        }
    }
}

/// The two directions of the dial's vendor channel. [`Hid`] is the real one; a
/// test can put a fake in its place.
pub trait Transport: Send + Sync + 'static {
    /// Sends one report. One that isn't sent within `limit` is given up on, and
    /// fails as [`timed_out`] does.
    fn write(&self, report: &[u8; REPORT_LEN], limit: Duration) -> io::Result<()>;
    /// Waits for one report and says how long it is; `None` once `stop` is set.
    fn read(&self, report: &mut [u8; REPORT_LEN], stop: &OwnedHandle) -> io::Result<Option<usize>>;
}

/// Windows' "this operation returned because the timeout period expired".
pub fn timed_out() -> io::Error {
    io::Error::from_raw_os_error(ERROR_TIMEOUT as i32)
}

/// A write on its way: Windows holds on to all of this until it's over.
struct Pending {
    overlapped: OVERLAPPED,
    report: [u8; REPORT_LEN],
}

/// Sends one report on the overlapped `handle`, with `done` a manual-reset event
/// nothing else is using. If Windows won't give the write back when it's
/// cancelled, its memory stays Windows' for good, and `kept` says so: `done` is
/// spoken for from then on.
fn write_within(handle: HANDLE, done: HANDLE, report: &[u8; REPORT_LEN], limit: Duration, kept: &AtomicBool) -> io::Result<()> {
    let wait = |limit: Duration| limit.as_millis().min(u32::MAX as u128 - 1) as u32;
    // SAFETY: `pending` is on the heap and outlives the write: it's freed only
    // once the write is over, and otherwise leaked below.
    unsafe {
        let mut pending = Box::new(Pending { overlapped: mem::zeroed(), report: *report });
        pending.overlapped.hEvent = done;
        if WriteFile(handle, pending.report.as_ptr(), REPORT_LEN as u32, ptr::null_mut(), &mut pending.overlapped) == 0 {
            let code = GetLastError();
            if code != ERROR_IO_PENDING {
                return Err(io::Error::from_raw_os_error(code as i32));
            }
        }
        if WaitForSingleObject(done, wait(limit)) != WAIT_OBJECT_0 {
            CancelIoEx(handle, &pending.overlapped);
            if WaitForSingleObject(done, wait(CANCEL_LIMIT)) != WAIT_OBJECT_0 {
                mem::forget(pending);
                kept.store(true, Ordering::Release);
                return Err(timed_out());
            }
        }
        let mut sent = 0u32;
        if GetOverlappedResult(handle, &pending.overlapped, &mut sent, 0) != 0 {
            return Ok(());
        }
        match GetLastError() {
            ERROR_OPERATION_ABORTED => Err(timed_out()),
            code => Err(io::Error::from_raw_os_error(code as i32)),
        }
    }
}

/// The dial over Windows' HID driver.
pub struct Hid {
    writer: OwnedHandle,
    reader: OwnedHandle,
    /// Set when a read is over.
    read_done: OwnedHandle,
    /// Set when a write is over.
    write_done: OwnedHandle,
    /// A write that timed out never came back, so no other can start.
    write_kept: AtomicBool,
}

impl Hid {
    fn open(path: &[u16]) -> Result<Self, Error> {
        Ok(Self {
            writer: hid::open(path, true).map_err(during("opening the dial to write"))?,
            reader: hid::open(path, false).map_err(during("opening the dial to read"))?,
            read_done: new_event(true)?,
            write_done: new_event(true)?,
            write_kept: AtomicBool::new(false),
        })
    }
}

impl Transport for Hid {
    fn write(&self, report: &[u8; REPORT_LEN], limit: Duration) -> io::Result<()> {
        if self.write_kept.load(Ordering::Acquire) {
            return Err(timed_out());
        }
        write_within(self.writer.raw(), self.write_done.raw(), report, limit, &self.write_kept)
    }

    /// Waits on the read without polling.
    fn read(&self, report: &mut [u8; REPORT_LEN], stop: &OwnedHandle) -> io::Result<Option<usize>> {
        let reader = self.reader.raw();
        // SAFETY: `ov` and `report` live until the I/O is complete or cancelled
        // and waited for below.
        unsafe {
            let mut ov: OVERLAPPED = mem::zeroed();
            ov.hEvent = self.read_done.raw();
            if ReadFile(reader, report.as_mut_ptr(), REPORT_LEN as u32, ptr::null_mut(), &mut ov) == 0
                && GetLastError() != ERROR_IO_PENDING
            {
                return Err(io::Error::last_os_error());
            }
            let waits = [self.read_done.raw(), stop.raw()];
            let mut got = 0u32;
            if WaitForMultipleObjects(2, waits.as_ptr(), 0, INFINITE) != WAIT_OBJECT_0 {
                CancelIoEx(reader, &ov);
                GetOverlappedResult(reader, &ov, &mut got, 1);
                return Ok(None);
            }
            if GetOverlappedResult(reader, &ov, &mut got, 0) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Some(got as usize))
        }
    }
}

struct Shared<T> {
    transport: T,
    stop: OwnedHandle,
    outbox: Mutex<Outbox>,
    /// The writer has something to do.
    ready: OwnedHandle,
    heartbeat_on: AtomicBool,
}

impl<T: Transport> Shared<T> {
    /// Writes now, for as long as the radio gets. Only one write at a time:
    /// the handshake's goes before the writer has anything to do.
    fn write(&self, command: Command) -> io::Result<()> {
        self.transport.write(&encode_report(&command.to_plain()), WRITE_LIMIT)
    }

    /// Waits for the session's threads to be told to stop, at most `limit`.
    fn stopped_within(&self, limit: Duration) -> bool {
        // SAFETY: valid event handle, set once the writer has finished.
        unsafe { WaitForSingleObject(self.stop.raw(), limit.as_millis().min(u32::MAX as u128 - 1) as u32) == WAIT_OBJECT_0 }
    }

    /// Queues a command for the writer.
    fn send(&self, command: Command) -> io::Result<()> {
        let taken = self.outbox.lock().unwrap_or_else(|p| p.into_inner()).push(command);
        // SAFETY: valid event handle; the writer waits on it.
        unsafe { SetEvent(self.ready.raw()) };
        if taken { Ok(()) } else { Err(io::Error::other("the session is ending")) }
    }

    /// Lets the writer finish what's queued and end the session.
    fn close(&self) {
        self.outbox.lock().unwrap_or_else(|p| p.into_inner()).closed = true;
        // SAFETY: valid event handle; the writer waits on it.
        unsafe { SetEvent(self.ready.raw()) };
    }
}

/// A live connected-mode session. Keys and knob report to this session only;
/// the dial sends no keystrokes to Windows while it lasts.
pub struct Dial<T: Transport = Hid> {
    shared: Arc<Shared<T>>,
    events: Receiver<DialEvent>,
    pending: VecDeque<DialEvent>,
    /// The reader and the heartbeat, which end when they're told to.
    threads: Vec<JoinHandle<()>>,
    writer: Option<JoinHandle<()>>,
    handed_back: bool,
}

impl Dial {
    /// Finds the dial, does the handshake (checking it is genuine) and starts the heartbeat.
    pub fn connect() -> Result<Self, Error> {
        let path = hid::find_vendor_channel()?.ok_or(Error::NotFound)?;
        Self::over(Hid::open(&path)?)
    }
}

impl<T: Transport> Dial<T> {
    /// Does the handshake with the dial at the end of `transport` and starts the heartbeat.
    pub fn over(transport: T) -> Result<Self, Error> {
        let shared = Arc::new(Shared {
            transport,
            stop: new_event(true)?,
            outbox: Mutex::new(Outbox::default()),
            ready: new_event(false)?,
            heartbeat_on: AtomicBool::new(false),
        });
        let (tx, events) = mpsc::channel();
        let threads = vec![
            spawn("nightsky-read", {
                let (shared, tx) = (shared.clone(), tx.clone());
                move || read_loop(&shared, &tx)
            })?,
            spawn("nightsky-heartbeat", {
                let shared = shared.clone();
                move || heartbeat_loop(&shared)
            })?,
        ];
        let writer = Some(spawn("nightsky-write", {
            let shared = shared.clone();
            move || write_loop(&shared, &tx)
        })?);
        let mut dial = Self { shared, events, pending: VecDeque::new(), threads, writer, handed_back: false };
        dial.unlock()?;
        dial.shared.heartbeat_on.store(true, Ordering::Release);
        dial.send(Command::Heartbeat { online: true })?;
        Ok(dial)
    }

    fn unlock(&mut self) -> Result<(), Error> {
        let challenge = Challenge(random_bytes()?);
        self.shared.write(Command::Unlock(challenge)).map_err(during("sending the handshake"))?;
        let deadline = Instant::now() + UNLOCK_TIMEOUT;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            match self.events.recv_timeout(left) {
                Ok(DialEvent::Message(Message::UnlockReply { index, value })) => {
                    return if challenge.verify(index, value) { Ok(()) } else { Err(Error::UnlockFailed) };
                }
                Ok(DialEvent::Disconnected) => return Err(Error::UnlockFailed),
                Ok(other) => self.pending.push_back(other),
                Err(_) => break,
            }
        }
        Err(Error::UnlockFailed)
    }

    /// Queues one command. Replies arrive later as [`DialEvent::Message`].
    pub fn send(&self, command: Command) -> Result<(), Error> {
        Ok(self.shared.send(command)?)
    }

    /// A cloneable handle for sending commands from other threads.
    pub fn handle(&self) -> DialHandle<T> {
        DialHandle { shared: self.shared.clone() }
    }

    /// Next event, waiting as long as it takes. Returns
    /// [`DialEvent::Disconnected`] when the dial goes away or the session is
    /// shut down through a [`DialHandle`].
    pub fn recv(&mut self) -> DialEvent {
        if let Some(event) = self.pending.pop_front() {
            return event;
        }
        self.events.recv().unwrap_or(DialEvent::Disconnected)
    }

    /// Next event, waiting at most `timeout`.
    pub fn recv_timeout(&mut self, timeout: Duration) -> Option<DialEvent> {
        if let Some(event) = self.pending.pop_front() {
            return Some(event);
        }
        match self.events.recv_timeout(timeout) {
            Ok(event) => Some(event),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(DialEvent::Disconnected),
        }
    }

    /// Stops the heartbeat and returns the dial to its stored shortcuts at once.
    pub fn hand_back(&mut self) -> Result<(), Error> {
        self.shared.heartbeat_on.store(false, Ordering::Release);
        self.handed_back = true;
        self.send(Command::Heartbeat { online: false })
    }
}

/// Sends commands to a live session from any thread.
pub struct DialHandle<T: Transport = Hid> {
    shared: Arc<Shared<T>>,
}

impl<T: Transport> Clone for DialHandle<T> {
    fn clone(&self) -> Self {
        Self { shared: self.shared.clone() }
    }
}

impl<T: Transport> DialHandle<T> {
    /// Queues one command; this never waits for the radio.
    pub fn send(&self, command: Command) -> Result<(), Error> {
        Ok(self.shared.send(command)?)
    }

    /// Hands the dial back and ends the session once what's queued has gone
    /// out: the owner's [`Dial::recv`] then returns [`DialEvent::Disconnected`].
    pub fn shut_down(&self) {
        self.shared.heartbeat_on.store(false, Ordering::Release);
        let _ = self.shared.send(Command::Heartbeat { online: false });
        self.shared.close();
    }

    /// Waits for a shut-down to reach the dial, at most `limit`. True if it did.
    pub fn wait_for_shut_down(&self, limit: Duration) -> bool {
        self.shared.stopped_within(limit)
    }
}

impl<T: Transport> Drop for Dial<T> {
    fn drop(&mut self) {
        if !self.handed_back && self.shared.heartbeat_on.load(Ordering::Acquire) {
            let _ = self.hand_back();
        }
        // The writer finishes, then stops the other threads. A radio that's
        // stuck doesn't hold this up: the writer ends by itself when its write
        // does, and it has its own hold on what it's using.
        self.shared.close();
        if !self.shared.stopped_within(LAST_WRITES_LIMIT) {
            // SAFETY: valid event handle; the session's threads wait on it.
            unsafe { SetEvent(self.shared.stop.raw()) };
        }
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        if let Some(writer) = self.writer.take().filter(JoinHandle::is_finished) {
            let _ = writer.join();
        }
    }
}

/// Names the step in an error, so a failed connect says where it failed.
fn during(step: &'static str) -> impl Fn(io::Error) -> io::Error {
    move |e| io::Error::new(e.kind(), format!("{step}: {e}"))
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> io::Result<JoinHandle<()>> {
    std::thread::Builder::new().name(name.into()).stack_size(64 * 1024).spawn(f)
}

fn new_event(manual_reset: bool) -> io::Result<OwnedHandle> {
    // SAFETY: initially clear, unnamed event.
    OwnedHandle::from_raw(unsafe { CreateEventW(ptr::null(), manual_reset as i32, 0, ptr::null()) })
}

fn random_bytes<const N: usize>() -> io::Result<[u8; N]> {
    let mut buf = [0u8; N];
    // SAFETY: system RNG writes exactly N bytes into the buffer.
    let status = unsafe { BCryptGenRandom(ptr::null_mut(), buf.as_mut_ptr(), N as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status != 0 { Err(io::Error::other("system random generator failed")) } else { Ok(buf) }
}

/// Takes each report as it comes; exits on stop or when the dial goes away.
fn read_loop<T: Transport>(shared: &Shared<T>, tx: &Sender<DialEvent>) {
    let mut buf = [0u8; REPORT_LEN];
    loop {
        match shared.transport.read(&mut buf, &shared.stop) {
            Ok(None) => return,
            Ok(Some(got)) => {
                if let Some(plain) = decode_report(&buf[..got]) {
                    if tx.send(DialEvent::Message(Message::parse(&plain))).is_err() {
                        return;
                    }
                }
            }
            Err(_) => {
                let _ = tx.send(DialEvent::Disconnected);
                return;
            }
        }
    }
}

/// Does every write, in order, until the session is closed and all of it has
/// gone out. Then it stops the other threads, which is what says it's over.
/// Told to stop first, it leaves the rest.
fn write_loop<T: Transport>(shared: &Shared<T>, tx: &Sender<DialEvent>) {
    let mut failing = false;
    loop {
        // SAFETY: valid event handle.
        unsafe { WaitForSingleObject(shared.ready.raw(), INFINITE) };
        loop {
            if shared.stopped_within(Duration::ZERO) {
                return;
            }
            let (next, closed) = {
                let mut outbox = shared.outbox.lock().unwrap_or_else(|p| p.into_inner());
                (outbox.waiting.pop_front(), outbox.closed)
            };
            let Some(command) = next else {
                if closed {
                    // SAFETY: valid event handle; the session's threads wait on it.
                    unsafe { SetEvent(shared.stop.raw()) };
                    return;
                }
                break;
            };
            let sent = shared.write(command);
            let code = sent.as_ref().err().map(|e| e.raw_os_error().unwrap_or(0));
            if code == timed_out().raw_os_error() {
                shared.outbox.lock().unwrap_or_else(|p| p.into_inner()).only_the_last();
            }
            if command == (Command::Heartbeat { online: true }) {
                if let (Some(code), false) = (code, failing) {
                    let _ = tx.send(DialEvent::HeartbeatFailed(code));
                }
                failing = sent.is_err();
            } else if let Some(code) = code {
                let _ = tx.send(DialEvent::WriteFailed(code));
            }
        }
    }
}

fn heartbeat_loop<T: Transport>(shared: &Shared<T>) {
    // SAFETY: valid event handle; the wait doubles as the 1 s sleep.
    while unsafe { WaitForSingleObject(shared.stop.raw(), HEARTBEAT_EVERY_MS) } != WAIT_OBJECT_0 {
        if shared.heartbeat_on.load(Ordering::Acquire) {
            let _ = shared.send(Command::Heartbeat { online: true });
        }
    }
}

#[cfg(test)]
mod tests {
    use nightsky_protocol::{Control, REPORT_ID};

    use super::*;
    use crate::fake::{FakeDial, Unlock};

    const BEAT: Command = Command::Heartbeat { online: true };
    const HAND_BACK: Command = Command::Heartbeat { online: false };
    /// Windows' "the device is not connected".
    const NOT_CONNECTED: i32 = 1167;
    const NAP: [u8; 3] = [0x8B, 0x0D, 0x01];
    const WOKE: [u8; 3] = [0x8B, 0x0D, 0x00];
    const KEY_DOWN: [u8; 4] = [0x8B, 0x10, 0x02, 0x01];

    fn waiting(outbox: &Outbox) -> Vec<Command> {
        outbox.waiting.iter().copied().collect()
    }

    fn connected() -> (FakeDial, Dial<FakeDial>) {
        let fake = FakeDial::default();
        let dial = Dial::over(fake.clone()).unwrap_or_else(|e| panic!("{e}"));
        (fake, dial)
    }

    fn connect_error(fake: &FakeDial) -> Error {
        Dial::over(fake.clone()).err().expect("the connect should fail")
    }

    fn count(sent: &[Command], command: Command) -> usize {
        sent.iter().filter(|c| **c == command).count()
    }

    fn without_beats(sent: &[Command]) -> Vec<Command> {
        sent.iter().copied().filter(|c| *c != BEAT).collect()
    }

    /// A few more beats go out: the writer has finished the ones before them.
    fn more_beats(fake: &FakeDial, more: usize) {
        let from = count(&fake.sent(), BEAT);
        fake.wait_until(|sent| count(sent, BEAT) >= from + more);
    }

    /// Time for several beats to go out, if any were going to.
    fn long_enough_for_beats() {
        std::thread::sleep(Duration::from_millis(HEARTBEAT_EVERY_MS as u64 * 8));
    }

    fn next_event(dial: &mut Dial<FakeDial>) -> DialEvent {
        dial.recv_timeout(Duration::from_secs(10)).expect("an event")
    }

    fn input() -> DialEvent {
        DialEvent::Message(Message::Input { control: Control::TopMiddle, pressed: true })
    }

    #[test]
    fn the_right_answer_unlocks_and_the_first_beat_follows_it() {
        let (fake, _dial) = connected();
        let sent = fake.wait_until(|sent| sent.len() >= 2);
        assert!(matches!(sent[0], Command::Unlock(_)));
        assert_eq!(sent[1], BEAT);
    }

    #[test]
    fn each_session_asks_a_new_question() {
        let (first, _one) = connected();
        let (second, _two) = connected();
        assert_ne!(first.sent()[0], second.sent()[0]);
    }

    #[test]
    fn a_wrong_answer_is_refused_with_no_heartbeat() {
        let fake = FakeDial::answering(Unlock::Wrong);
        assert!(matches!(connect_error(&fake), Error::UnlockFailed));
        long_enough_for_beats();
        let sent = fake.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(matches!(sent[0], Command::Unlock(_)));
    }

    #[test]
    fn no_answer_gives_up_in_time_with_no_heartbeat() {
        let fake = FakeDial::answering(Unlock::Silent);
        let start = Instant::now();
        assert!(matches!(connect_error(&fake), Error::UnlockFailed));
        assert!(start.elapsed() >= UNLOCK_TIMEOUT);
        assert_eq!(fake.sent().len(), 1);
    }

    #[test]
    fn a_dial_that_goes_away_during_the_unlock_gets_retried() {
        let fake = FakeDial::default();
        fake.fail_read(NOT_CONNECTED);
        assert!(matches!(connect_error(&fake), Error::UnlockFailed));
    }

    #[test]
    fn an_unlock_that_cant_be_sent_says_so() {
        let fake = FakeDial::default();
        fake.fail_writes(Some(NOT_CONNECTED));
        let error = connect_error(&fake);
        assert!(matches!(&error, Error::Io(e) if e.raw_os_error().is_none()), "{error:?}");
        assert!(error.to_string().contains("sending the handshake"), "{error}");
    }

    #[test]
    fn what_arrives_before_the_unlock_reply_waits_its_turn() {
        let fake = FakeDial::default();
        fake.deliver(&KEY_DOWN);
        fake.deliver(&NAP);
        let mut dial = Dial::over(fake.clone()).unwrap_or_else(|e| panic!("{e}"));
        fake.deliver(&WOKE);
        assert_eq!(next_event(&mut dial), input());
        assert_eq!(next_event(&mut dial), DialEvent::Message(Message::Nap(true)));
        assert_eq!(next_event(&mut dial), DialEvent::Message(Message::Nap(false)));
    }

    #[test]
    fn the_heartbeat_keeps_going_until_the_dial_is_handed_back() {
        let (fake, mut dial) = connected();
        more_beats(&fake, 3);
        dial.hand_back().unwrap_or_else(|e| panic!("{e}"));
        let sent = fake.wait_until(|sent| sent.last() == Some(&HAND_BACK));
        long_enough_for_beats();
        assert_eq!(fake.sent(), sent);
    }

    #[test]
    fn a_failing_heartbeat_is_said_once_for_each_run_of_failures() {
        let (fake, mut dial) = connected();
        fake.fail_writes(Some(NOT_CONNECTED));
        assert_eq!(next_event(&mut dial), DialEvent::HeartbeatFailed(NOT_CONNECTED));
        more_beats(&fake, 3);
        assert_eq!(dial.recv_timeout(Duration::ZERO), None);
        // Beats get through again, so the next failure is news.
        fake.fail_writes(None);
        more_beats(&fake, 2);
        fake.fail_writes(Some(31));
        assert_eq!(next_event(&mut dial), DialEvent::HeartbeatFailed(31));
    }

    #[test]
    fn another_command_that_fails_is_reported_each_time() {
        let (fake, mut dial) = connected();
        more_beats(&fake, 1);
        fake.fail_writes(Some(31));
        let writes = |dial: &mut Dial<FakeDial>| {
            dial.send(Command::GetBattery).unwrap_or_else(|e| panic!("{e}"));
            loop {
                if let DialEvent::WriteFailed(code) = next_event(dial) {
                    return code;
                }
            }
        };
        assert_eq!(writes(&mut dial), 31);
        assert_eq!(writes(&mut dial), 31);
    }

    #[test]
    fn dropping_the_session_hands_the_dial_back_once() {
        let (fake, dial) = connected();
        drop(dial);
        let sent = fake.sent();
        assert_eq!(sent.last(), Some(&HAND_BACK));
        assert_eq!(count(&sent, HAND_BACK), 1);
    }

    #[test]
    fn a_hand_back_isnt_repeated_when_the_session_goes() {
        let (fake, mut dial) = connected();
        dial.hand_back().unwrap_or_else(|e| panic!("{e}"));
        drop(dial);
        assert_eq!(count(&fake.sent(), HAND_BACK), 1);
    }

    #[test]
    fn shutting_down_sends_whats_queued_then_hands_back_and_ends() {
        let (fake, mut dial) = connected();
        let handle = dial.handle();
        assert!(!handle.wait_for_shut_down(Duration::from_millis(1)));
        handle.send(Command::SetMotorStrength(255)).unwrap_or_else(|e| panic!("{e}"));
        handle.shut_down();
        assert!(handle.wait_for_shut_down(Duration::from_secs(10)));
        assert_eq!(dial.recv(), DialEvent::Disconnected);
        assert_eq!(dial.recv_timeout(Duration::ZERO), Some(DialEvent::Disconnected));
        let sent = without_beats(&fake.sent());
        assert_eq!(sent[1..], [Command::SetMotorStrength(255), HAND_BACK]);
        // Nothing more goes out, and nothing more is taken.
        assert!(handle.send(Command::GetBattery).is_err());
        assert!(dial.send(Command::GetBattery).is_err());
        drop(dial);
        assert_eq!(without_beats(&fake.sent()).len(), sent.len());
    }

    #[test]
    fn a_second_shut_down_changes_nothing() {
        let (fake, dial) = connected();
        let handle = dial.handle();
        handle.shut_down();
        handle.shut_down();
        drop(dial);
        assert_eq!(count(&fake.sent(), HAND_BACK), 1);
    }

    #[test]
    fn a_handle_outliving_its_session_is_harmless() {
        let (fake, dial) = connected();
        let handle = dial.handle();
        drop(dial);
        let sent = fake.sent();
        assert!(handle.send(Command::GetBattery).is_err());
        handle.shut_down();
        assert!(handle.wait_for_shut_down(Duration::ZERO));
        assert_eq!(fake.sent(), sent);
    }

    #[test]
    fn the_writer_keeps_order_and_nobody_waits_for_a_stuck_radio() {
        let (fake, dial) = connected();
        more_beats(&fake, 1);
        fake.hold_writes(true);
        let order = [Command::GetVersion, Command::SetMotorStrength(10), Command::GetBattery, Command::GetSleepTime];
        for command in order {
            dial.send(command).unwrap_or_else(|e| panic!("{e}"));
        }
        fake.hold_writes(false);
        let sent = fake.wait_until(|sent| sent.contains(&Command::GetSleepTime));
        assert_eq!(without_beats(&sent)[1..], order);
    }

    #[test]
    fn a_stuck_radio_loses_the_oldest_commands_but_never_the_hand_back() {
        let (fake, dial) = connected();
        more_beats(&fake, 1);
        fake.hold_writes(true);
        for _ in 0..MOST_WAITING * 2 {
            dial.send(Command::GetBattery).unwrap_or_else(|e| panic!("{e}"));
        }
        dial.handle().shut_down();
        fake.hold_writes(false);
        let sent = fake.wait_until(|sent| sent.last() == Some(&HAND_BACK));
        // One write may already have been waiting on the radio.
        assert!(count(&sent, Command::GetBattery) <= MOST_WAITING + 1, "{sent:?}");
    }

    const TIMED_OUT: i32 = ERROR_TIMEOUT as i32;

    #[test]
    fn a_write_the_radio_never_takes_is_a_failed_write() {
        let (fake, mut dial) = connected();
        more_beats(&fake, 1);
        fake.hold_writes(true);
        dial.send(Command::GetBattery).unwrap_or_else(|e| panic!("{e}"));
        let failed = next_failure(&mut dial);
        fake.hold_writes(false);
        assert_eq!(failed, TIMED_OUT);
        // And the session carries on when the radio does.
        more_beats(&fake, 2);
    }

    /// The Windows error of the next failed write.
    fn next_failure(dial: &mut Dial<FakeDial>) -> i32 {
        loop {
            if let DialEvent::WriteFailed(code) | DialEvent::HeartbeatFailed(code) = next_event(dial) {
                return code;
            }
        }
    }

    #[test]
    fn a_handshake_the_radio_never_takes_gives_up_in_time() {
        let fake = FakeDial::default();
        fake.hold_writes(true);
        let start = Instant::now();
        let error = connect_error(&fake);
        fake.hold_writes(false);
        assert!(error.to_string().contains("sending the handshake"), "{error}");
        assert!(start.elapsed() >= WRITE_LIMIT - Duration::from_millis(16), "a wait can end a tick early");
    }

    #[test]
    fn a_stuck_radio_goes_straight_to_the_hand_back_as_the_session_ends() {
        let (fake, dial) = connected();
        more_beats(&fake, 1);
        fake.hold_writes(true);
        for _ in 0..MOST_WAITING {
            dial.send(Command::GetBattery).unwrap_or_else(|e| panic!("{e}"));
        }
        let start = Instant::now();
        drop(dial);
        let (sent, took) = (fake.sent(), start.elapsed());
        fake.hold_writes(false);
        assert!(took < LAST_WRITES_LIMIT, "{took:?}");
        assert_eq!(sent.last(), Some(&HAND_BACK));
        // One write may already have been waiting on the radio.
        assert!(count(&sent, Command::GetBattery) <= 1, "{sent:?}");
    }

    #[test]
    fn a_session_doesnt_wait_for_a_write_that_never_ends() {
        let (fake, dial) = connected();
        more_beats(&fake, 1);
        fake.hang_writes(true);
        let start = Instant::now();
        drop(dial);
        let took = start.elapsed();
        fake.hang_writes(false);
        // The session waits for the writer as long as the limit, then goes:
        // Windows' wait can end a clock tick early (2299.86 ms of 2300 on a
        // CI runner), as in the handshake test above.
        assert!(took >= LAST_WRITES_LIMIT - Duration::from_millis(16), "{took:?}");
        assert!(took < LAST_WRITES_LIMIT * 4, "{took:?}");
    }

    #[test]
    fn only_a_hand_back_outlasts_a_timeout_and_only_as_the_session_ends() {
        let mut outbox = Outbox::default();
        outbox.push(Command::GetBattery);
        outbox.push(BEAT);
        outbox.only_the_last();
        assert_eq!(waiting(&outbox), [Command::GetBattery, BEAT]);
        outbox.push(HAND_BACK);
        outbox.only_the_last();
        assert_eq!(waiting(&outbox), [HAND_BACK]);
        let mut empty = Outbox { closed: true, ..Outbox::default() };
        empty.only_the_last();
        assert_eq!(waiting(&empty), []);
    }

    /// An overlapped pipe stands in for the dial: with no room in it, a write
    /// waits until the other end reads, as one waits for a radio that's stuck.
    fn pipe() -> (OwnedHandle, OwnedHandle) {
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::IntoRawHandle;

        use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, PIPE_ACCESS_INBOUND};
        use windows_sys::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE, PIPE_WAIT};

        let name = format!(r"\\.\pipe\nightsky-device-test-{}-{:?}", std::process::id(), std::thread::current().id());
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: a null-terminated name and plain values.
        let server = unsafe { CreateNamedPipeW(wide.as_ptr(), PIPE_ACCESS_INBOUND, PIPE_TYPE_BYTE | PIPE_WAIT, 1, 0, 0, 0, ptr::null()) };
        let server = OwnedHandle::from_raw(server).unwrap_or_else(|e| panic!("{e}"));
        let client = std::fs::OpenOptions::new().write(true).custom_flags(FILE_FLAG_OVERLAPPED).open(&name).unwrap_or_else(|e| panic!("{e}"));
        let client = OwnedHandle::from_raw(client.into_raw_handle()).unwrap_or_else(|e| panic!("{e}"));
        (server, client)
    }

    #[test]
    fn a_real_write_nobody_takes_is_cancelled_at_the_limit() {
        let (_server, client) = pipe();
        let done = new_event(true).unwrap_or_else(|e| panic!("{e}"));
        let kept = AtomicBool::new(false);
        let start = Instant::now();
        let error = write_within(client.raw(), done.raw(), &[7; REPORT_LEN], Duration::from_millis(100), &kept).expect_err("nobody reads");
        assert_eq!(error.raw_os_error(), Some(TIMED_OUT));
        assert!(start.elapsed() >= Duration::from_millis(90), "a wait can end a tick early");
        assert!(!kept.load(Ordering::Acquire), "cancelling gave it back");
    }

    #[test]
    fn a_real_write_that_gets_taken_goes_through_whole() {
        let (server, client) = pipe();
        let done = new_event(true).unwrap_or_else(|e| panic!("{e}"));
        let kept = AtomicBool::new(false);
        let reader = std::thread::spawn(move || {
            let mut got = [0u8; REPORT_LEN];
            let mut count = 0u32;
            // SAFETY: a synchronous read into a buffer of the size passed.
            unsafe { ReadFile(server.raw(), got.as_mut_ptr(), REPORT_LEN as u32, &mut count, ptr::null_mut()) };
            (got, count)
        });
        write_within(client.raw(), done.raw(), &[7; REPORT_LEN], Duration::from_secs(10), &kept).unwrap_or_else(|e| panic!("{e}"));
        let (got, count) = reader.join().expect("the read");
        assert_eq!((got, count), ([7; REPORT_LEN], REPORT_LEN as u32));
    }

    #[test]
    fn a_failed_read_says_disconnected_and_the_drop_still_tries_to_hand_back() {
        let (fake, mut dial) = connected();
        fake.fail_read(NOT_CONNECTED);
        assert_eq!(next_event(&mut dial), DialEvent::Disconnected);
        fake.fail_writes(Some(NOT_CONNECTED));
        drop(dial);
        assert_eq!(fake.sent().last(), Some(&HAND_BACK));
    }

    #[test]
    fn naps_and_wakes_come_through_and_the_session_carries_on() {
        let (fake, mut dial) = connected();
        fake.deliver(&NAP);
        assert_eq!(next_event(&mut dial), DialEvent::Message(Message::Nap(true)));
        fake.deliver(&WOKE);
        assert_eq!(next_event(&mut dial), DialEvent::Message(Message::Nap(false)));
        more_beats(&fake, 2);
    }

    #[test]
    fn reports_from_elsewhere_and_short_ones_are_passed_over() {
        let (fake, mut dial) = connected();
        fake.deliver_raw(&[0x02, 0xE9, 0x00]);
        fake.deliver_raw(&[REPORT_ID, 1, 2]);
        fake.deliver_raw(&[]);
        fake.deliver(&KEY_DOWN);
        assert_eq!(next_event(&mut dial), input());
    }

    #[test]
    fn with_nothing_to_tell_a_wait_runs_out() {
        let (_fake, mut dial) = connected();
        assert_eq!(dial.recv_timeout(Duration::from_millis(1)), None);
    }

    #[test]
    fn commands_keep_their_order_and_repeats_collapse() {
        let mut outbox = Outbox::default();
        for command in [BEAT, BEAT, Command::SetMotorStrength(10), Command::SetMotorStrength(20), BEAT] {
            assert!(outbox.push(command));
        }
        assert_eq!(waiting(&outbox), [BEAT, Command::SetMotorStrength(20), BEAT]);
    }

    #[test]
    fn a_hand_back_is_last_and_a_stuck_radio_cant_lose_it() {
        let mut outbox = Outbox::default();
        for i in 0..MOST_WAITING * 2 {
            outbox.push(if i % 2 == 0 { BEAT } else { Command::GetBattery });
        }
        assert_eq!(outbox.waiting.len(), MOST_WAITING);
        assert!(outbox.push(HAND_BACK));
        assert!(!outbox.push(BEAT));
        assert_eq!(outbox.waiting.back(), Some(&HAND_BACK));
    }
}
