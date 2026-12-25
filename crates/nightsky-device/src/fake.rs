//! A dial in memory, for tests. It answers the handshake, keeps what it was sent
//! and does what a test tells it to. Nothing here opens HID.

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use nightsky_protocol::{Challenge, Command, PLAIN_LEN, REPORT_LEN, decode_report, encode_report};
use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::System::Threading::WaitForSingleObject;

use crate::{OwnedHandle, Transport, timed_out};

/// The first entry of the table the real dial answers from.
const FIRST_ANSWER: u32 = 0x2014_1107;
/// How long [`FakeDial::wait_until`] waits before it fails the test.
const WAIT_LIMIT: Duration = Duration::from_secs(10);

/// How the fake answers the handshake.
#[derive(Clone, Copy, Debug, Default)]
pub enum Unlock {
    #[default]
    Right,
    Wrong,
    Silent,
}

#[derive(Default)]
struct State {
    unlock: Unlock,
    sent: Vec<Command>,
    inbox: VecDeque<Incoming>,
    write_error: Option<i32>,
    held: bool,
    /// Held, and no limit counts.
    hung: bool,
}

enum Incoming {
    Report(Vec<u8>),
    /// The read fails with this Windows error.
    Failure(i32),
}

/// One fake dial; its clones are the same dial, so a test keeps one while the
/// session owns another.
#[derive(Clone, Default)]
pub struct FakeDial(Arc<(Mutex<State>, Condvar)>);

impl FakeDial {
    pub fn answering(unlock: Unlock) -> Self {
        let fake = Self::default();
        fake.state().unlock = unlock;
        fake
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The dial sends a message, given as its plain bytes.
    pub fn deliver(&self, plain: &[u8]) {
        let mut full = [0u8; PLAIN_LEN];
        full[..plain.len()].copy_from_slice(plain);
        self.deliver_raw(&encode_report(&full));
    }

    /// A report arrives just as it is.
    pub fn deliver_raw(&self, report: &[u8]) {
        self.state().inbox.push_back(Incoming::Report(report.to_vec()));
    }

    /// The next read fails, as it does when the dial goes away.
    pub fn fail_read(&self, code: i32) {
        self.state().inbox.push_back(Incoming::Failure(code));
    }

    /// Every write fails with this Windows error from now on, or none does.
    pub fn fail_writes(&self, code: Option<i32>) {
        self.state().write_error = code;
    }

    /// While held, writes wait as they do on a stuck radio, and time out.
    pub fn hold_writes(&self, held: bool) {
        self.state().held = held;
        self.0.1.notify_all();
    }

    /// While hung, writes wait with no regard for their limit, as one that
    /// Windows won't give back does.
    pub fn hang_writes(&self, hung: bool) {
        self.state().hung = hung;
        self.0.1.notify_all();
    }

    /// Every command that reached the radio, failed ones too.
    pub fn sent(&self) -> Vec<Command> {
        self.state().sent.clone()
    }

    /// Waits until what was sent passes `check`, and gives it. Fails the test
    /// if that never happens.
    pub fn wait_until(&self, check: impl Fn(&[Command]) -> bool) -> Vec<Command> {
        let end = Instant::now() + WAIT_LIMIT;
        let mut state = self.state();
        while !check(&state.sent) {
            let left = end.checked_duration_since(Instant::now()).unwrap_or_else(|| panic!("the dial never saw it: {:?}", state.sent));
            state = self.0.1.wait_timeout(state, left).unwrap_or_else(|p| p.into_inner()).0;
        }
        state.sent.clone()
    }
}

impl Transport for FakeDial {
    fn write(&self, report: &[u8; REPORT_LEN], limit: Duration) -> io::Result<()> {
        let plain = decode_report(report).expect("the session sends whole reports");
        let command = read_back(&plain);
        let end = Instant::now() + limit;
        let mut state = self.state();
        state.sent.push(command);
        self.0.1.notify_all();
        while state.held || state.hung {
            if state.hung {
                state = self.0.1.wait(state).unwrap_or_else(|p| p.into_inner());
                continue;
            }
            let Some(left) = end.checked_duration_since(Instant::now()) else { return Err(timed_out()) };
            state = self.0.1.wait_timeout(state, left).unwrap_or_else(|p| p.into_inner()).0;
        }
        let failed = state.write_error;
        if let (Command::Unlock(challenge), None) = (command, failed) {
            if let Some(reply) = answer(state.unlock, challenge) {
                state.inbox.push_back(Incoming::Report(encode_report(&reply).to_vec()));
            }
        }
        self.0.1.notify_all();
        failed.map_or(Ok(()), |code| Err(io::Error::from_raw_os_error(code)))
    }

    fn read(&self, report: &mut [u8; REPORT_LEN], stop: &OwnedHandle) -> io::Result<Option<usize>> {
        loop {
            match self.state().inbox.pop_front() {
                Some(Incoming::Report(bytes)) => {
                    report[..bytes.len()].copy_from_slice(&bytes);
                    return Ok(Some(bytes.len()));
                }
                Some(Incoming::Failure(code)) => return Err(io::Error::from_raw_os_error(code)),
                None => {}
            }
            // SAFETY: valid event handle; the wait is this loop's pause.
            if unsafe { WaitForSingleObject(stop.raw(), 1) } == WAIT_OBJECT_0 {
                return Ok(None);
            }
        }
    }
}

/// The plain bytes of the dial's reply to a handshake, if it sends one.
fn answer(unlock: Unlock, Challenge(c): Challenge) -> Option<[u8; PLAIN_LEN]> {
    let right = FIRST_ANSWER ^ u32::from_le_bytes([c[1], c[2], c[3], c[4]]);
    let value = match unlock {
        Unlock::Right => right,
        Unlock::Wrong => !right,
        Unlock::Silent => return None,
    };
    let mut reply = [0u8; PLAIN_LEN];
    reply[..4].copy_from_slice(&[0x06, 0x02, 0x05, 0x11]);
    reply[5..9].copy_from_slice(&value.to_le_bytes());
    Some(reply)
}

/// The command a report's plain bytes came from.
fn read_back(plain: &[u8; PLAIN_LEN]) -> Command {
    match plain[..4] {
        [0x06, 0x02, 0x05, 0x01] => Command::Unlock(Challenge([plain[4], plain[5], plain[6], plain[7], plain[8]])),
        [0x06, 0x01, 0x23, 0x00] => Command::Heartbeat { online: plain[4] != 0 },
        [0x01, 0x06, 0x40, 0x04] => Command::SetMotorStrength(plain[4]),
        _ => [Command::GetVersion, Command::GetBattery, Command::GetSleepTime, Command::GetMotorStrength, Command::GetVibration]
            .into_iter()
            .find(|command| command.to_plain() == *plain)
            .expect("a command the fake knows"),
    }
}
