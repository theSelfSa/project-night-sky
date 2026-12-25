//! Server side for the background app: one thread accepts connections, one
//! small thread per client waits on its read and its outbox. Nothing polls.

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::{io, mem, ptr};

use serde_json::Value;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject};

use crate::pipe_name;

pub type ClientId = u64;

/// The longest line a client may send, so one that never sends a newline
/// can't grow `pending` for ever.
const MOST_IN_A_LINE: usize = 4 << 20;
/// How long to wait before trying again to open the pipe for new clients.
const INSTANCE_RETRY: std::time::Duration = std::time::Duration::from_secs(5);
/// A client's thread. Parsing a line recurses, up to 128 levels of nesting,
/// which takes under 128 KB in a release build and over 256 KB in a debug one.
const CLIENT_STACK: usize = 512 * 1024;

struct Handle(HANDLE);
// SAFETY: pipe and event handles may be used from any thread.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: owned handle.
        unsafe { CloseHandle(self.0) };
    }
}

fn event() -> io::Result<Handle> {
    // SAFETY: auto-reset, unnamed event.
    let h = unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) };
    if h.is_null() { Err(io::Error::last_os_error()) } else { Ok(Handle(h)) }
}

struct Peer {
    id: ClientId,
    kind: Mutex<String>,
    topics: Mutex<HashSet<String>>,
    outbox: Mutex<VecDeque<Vec<u8>>>,
    wake: Handle,
}

type OnMessage = dyn Fn(ClientId, &str, Value) + Send + Sync;
type OnTrouble = dyn Fn(String) + Send + Sync;

/// The background app's end of the channel.
pub struct Server {
    peers: Mutex<Vec<Arc<Peer>>>,
    on_message: Box<OnMessage>,
    on_trouble: Box<OnTrouble>,
    next_id: AtomicU64,
}

impl Server {
    /// Starts listening. `on_message(client, kind, message)` receives every
    /// message except `hello` and `subscribe`, on the client's thread.
    /// `on_trouble` hears about what goes wrong out of sight, for the log.
    pub fn start(on_message: impl Fn(ClientId, &str, Value) + Send + Sync + 'static, on_trouble: impl Fn(String) + Send + Sync + 'static) -> io::Result<Arc<Self>> {
        let server = Arc::new(Self { peers: Mutex::new(Vec::new()), on_message: Box::new(on_message), on_trouble: Box::new(on_trouble), next_id: AtomicU64::new(1) });
        let first = create_instance(true)?;
        let accept = server.clone();
        std::thread::Builder::new().name("nightsky-ipc".into()).stack_size(64 * 1024).spawn(move || accept.accept_loop(first))?;
        Ok(server)
    }

    /// Whether any client is subscribed to `topic`, to save making a message
    /// nobody would read.
    pub fn has_subscribers(&self, topic: &str) -> bool {
        self.peers.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|p| p.topics.lock().unwrap_or_else(|p| p.into_inner()).contains(topic))
    }

    /// Sends to every client subscribed to `topic`.
    pub fn broadcast(&self, topic: &str, message: &Value) {
        let line = to_line(message);
        for peer in self.peers.lock().unwrap_or_else(|p| p.into_inner()).iter() {
            if peer.topics.lock().unwrap_or_else(|p| p.into_inner()).contains(topic) {
                push(peer, line.clone());
            }
        }
    }

    /// Sends to every client of a kind (e.g. "vscode"); false when none is connected.
    pub fn send_to_kind(&self, kind: &str, message: &Value) -> bool {
        let line = to_line(message);
        let mut sent = false;
        for peer in self.peers.lock().unwrap_or_else(|p| p.into_inner()).iter() {
            if *peer.kind.lock().unwrap_or_else(|p| p.into_inner()) == kind {
                push(peer, line.clone());
                sent = true;
            }
        }
        sent
    }

    pub fn send(&self, client: ClientId, message: &Value) {
        if let Some(peer) = self.peers.lock().unwrap_or_else(|p| p.into_inner()).iter().find(|p| p.id == client) {
            push(peer, to_line(message));
        }
    }

    /// Kinds of the connected clients, for the settings app's status page.
    pub fn kinds(&self) -> Vec<String> {
        self.peers.lock().unwrap_or_else(|p| p.into_inner()).iter().map(|p| p.kind.lock().unwrap_or_else(|p| p.into_inner()).clone()).collect()
    }

    fn accept_loop(self: Arc<Self>, mut pipe: Handle) {
        let connected = match event() {
            Ok(connected) => connected,
            Err(e) => return (self.on_trouble)(format!("no more clients can connect: {e}")),
        };
        loop {
            // SAFETY: overlapped connect on our own pipe instance, waited below.
            let ok = unsafe {
                let mut ov: OVERLAPPED = mem::zeroed();
                ov.hEvent = connected.0;
                if ConnectNamedPipe(pipe.0, &mut ov) != 0 {
                    true
                } else {
                    match GetLastError() {
                        ERROR_PIPE_CONNECTED => true,
                        ERROR_IO_PENDING => {
                            let mut n = 0;
                            WaitForSingleObject(connected.0, INFINITE);
                            GetOverlappedResult(pipe.0, &ov, &mut n, 1) != 0
                        }
                        _ => false,
                    }
                }
            };
            match create_instance(false) {
                Ok(next) => {
                    let this = mem::replace(&mut pipe, next);
                    if ok {
                        self.serve_aside(this);
                    }
                }
                Err(e) => {
                    (self.on_trouble)(format!("clients can't connect for now: {e}"));
                    // Whoever just connected is still served.
                    if ok {
                        self.serve_aside(pipe);
                    }
                    pipe = loop {
                        std::thread::sleep(INSTANCE_RETRY);
                        if let Ok(next) = create_instance(false) {
                            (self.on_trouble)("clients can connect again".into());
                            break next;
                        }
                    };
                }
            }
        }
    }

    fn serve_aside(self: &Arc<Self>, pipe: Handle) {
        let server = self.clone();
        let spawned = std::thread::Builder::new()
            .name("nightsky-ipc-client".into())
            .stack_size(CLIENT_STACK)
            .spawn(move || server.serve(pipe));
        if let Err(e) = spawned {
            (self.on_trouble)(format!("a client couldn't be served: {e}"));
        }
    }

    fn serve(&self, pipe: Handle) {
        let Ok(wake) = event() else { return };
        let Ok(read_done) = event() else { return };
        let peer = Arc::new(Peer {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            kind: Mutex::new(String::from("unknown")),
            topics: Mutex::new(HashSet::new()),
            outbox: Mutex::new(VecDeque::new()),
            wake,
        });
        self.peers.lock().unwrap_or_else(|p| p.into_inner()).push(peer.clone());
        let mut buf = vec![0u8; 16 * 1024];
        let mut pending = Vec::new();
        'session: loop {
            // SAFETY: `ov` and `buf` outlive the read: it completes or the pipe
            // closes before this iteration ends.
            unsafe {
                let mut ov: OVERLAPPED = mem::zeroed();
                ov.hEvent = read_done.0;
                if ReadFile(pipe.0, buf.as_mut_ptr(), buf.len() as u32, ptr::null_mut(), &mut ov) == 0
                    && GetLastError() != ERROR_IO_PENDING
                {
                    break;
                }
                loop {
                    let waits = [read_done.0, peer.wake.0];
                    let which = WaitForMultipleObjects(2, waits.as_ptr(), 0, INFINITE);
                    if which == WAIT_OBJECT_0 {
                        let mut n = 0;
                        if GetOverlappedResult(pipe.0, &ov, &mut n, 0) == 0 {
                            break 'session;
                        }
                        pending.extend_from_slice(&buf[..n as usize]);
                        let Some(lines) = take_lines(&mut pending) else {
                            (self.on_trouble)("a client sent too long a line and was dropped".into());
                            break 'session;
                        };
                        for line in lines {
                            if let Ok(message) = serde_json::from_slice::<Value>(&line) {
                                self.handle(&peer, message);
                            }
                        }
                        break;
                    }
                    if !self.flush(&pipe, &peer) {
                        // The read still uses `ov` and `buf`: it has to be over
                        // before they go.
                        CancelIoEx(pipe.0, &ov);
                        let mut n = 0;
                        GetOverlappedResult(pipe.0, &ov, &mut n, 1);
                        break 'session;
                    }
                }
            }
        }
        // SAFETY: closing our end of the pipe.
        unsafe { DisconnectNamedPipe(pipe.0) };
        self.peers.lock().unwrap_or_else(|p| p.into_inner()).retain(|p| p.id != peer.id);
    }

    fn handle(&self, peer: &Peer, message: Value) {
        match message.get("op").and_then(Value::as_str) {
            Some("hello") => {
                if let Some(kind) = message.get("client").and_then(Value::as_str) {
                    *peer.kind.lock().unwrap_or_else(|p| p.into_inner()) = kind.to_string();
                }
            }
            Some("subscribe") => {
                let mut topics = peer.topics.lock().unwrap_or_else(|p| p.into_inner());
                for t in message.get("topics").and_then(Value::as_array).into_iter().flatten() {
                    if let Some(t) = t.as_str() {
                        topics.insert(t.to_string());
                    }
                }
            }
            _ => {
                let kind = peer.kind.lock().unwrap_or_else(|p| p.into_inner()).clone();
                (self.on_message)(peer.id, &kind, message);
            }
        }
    }

    /// Writes everything waiting in the outbox; false when the client is gone.
    fn flush(&self, pipe: &Handle, peer: &Peer) -> bool {
        let Ok(done) = event() else { return false };
        loop {
            let Some(line) = peer.outbox.lock().unwrap_or_else(|p| p.into_inner()).pop_front() else { return true };
            // SAFETY: the write is waited for before `line` and `ov` go away.
            unsafe {
                let mut ov: OVERLAPPED = mem::zeroed();
                ov.hEvent = done.0;
                let mut n = 0;
                if WriteFile(pipe.0, line.as_ptr(), line.len() as u32, ptr::null_mut(), &mut ov) == 0
                    && GetLastError() != ERROR_IO_PENDING
                {
                    return false;
                }
                if GetOverlappedResult(pipe.0, &ov, &mut n, 1) == 0 {
                    return false;
                }
            }
        }
    }
}

/// Takes the finished lines out of `pending`. `None` when what's left is too
/// long to be a line.
fn take_lines(pending: &mut Vec<u8>) -> Option<Vec<Vec<u8>>> {
    let mut lines = Vec::new();
    while let Some(end) = pending.iter().position(|&b| b == b'\n') {
        lines.push(pending.drain(..=end).collect());
    }
    (pending.len() <= MOST_IN_A_LINE).then_some(lines)
}

fn to_line(message: &Value) -> Vec<u8> {
    let mut line = serde_json::to_vec(message).unwrap_or_default();
    line.push(b'\n');
    line
}

fn push(peer: &Peer, line: Vec<u8>) {
    let mut outbox = peer.outbox.lock().unwrap_or_else(|p| p.into_inner());
    // A client that stops reading must not grow memory forever.
    if outbox.len() < 512 {
        outbox.push_back(line);
    }
    drop(outbox);
    // SAFETY: valid event handle.
    unsafe { SetEvent(peer.wake.0) };
}

/// A pipe instance only the current user (and SYSTEM) can open.
fn create_instance(first: bool) -> io::Result<Handle> {
    create_named(&pipe_name(), first)
}

fn create_named(name: &str, first: bool) -> io::Result<Handle> {
    let sddl: Vec<u16> = "D:P(A;;GA;;;OW)(A;;GA;;;SY)\0".encode_utf16().collect();
    let name: Vec<u16> = format!("{name}\0").encode_utf16().collect();
    // SAFETY: the descriptor is freed after the pipe is created.
    unsafe {
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, ptr::null_mut()) == 0 {
            return Err(io::Error::last_os_error());
        }
        let attrs = SECURITY_ATTRIBUTES {
            nLength: mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        // FILE_FLAG_FIRST_PIPE_INSTANCE: refuse to start if another process owns the name.
        let first_flag = if first { 0x0008_0000 } else { 0 };
        let h = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | first_flag,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            64 * 1024,
            64 * 1024,
            0,
            &attrs,
        );
        LocalFree(descriptor);
        if h == INVALID_HANDLE_VALUE { Err(io::Error::last_os_error()) } else { Ok(Handle(h)) }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{File, OpenOptions};
    use std::io::{BufRead, BufReader, Write};
    use std::sync::mpsc::{self, Receiver};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use serde_json::json;

    use super::*;

    const WAIT: Duration = Duration::from_secs(10);

    fn quiet_server() -> Server {
        Server { peers: Mutex::new(Vec::new()), on_message: Box::new(|_, _, _| {}), on_trouble: Box::new(|_| {}), next_id: AtomicU64::new(1) }
    }

    /// A client on a pipe of its own, with a server thread like a real one.
    /// The pipe's name is unique to the test: the app's own is never touched.
    struct Session {
        server: Arc<Server>,
        client: File,
        heard: Receiver<(String, Value)>,
        trouble: Receiver<String>,
        thread: JoinHandle<()>,
    }

    fn session() -> Session {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!(r"\\.\pipe\nightsky-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let pipe = create_named(&name, true).unwrap();
        let client = OpenOptions::new().read(true).write(true).open(&name).unwrap();
        let (say, heard) = mpsc::channel();
        let (warn, trouble) = mpsc::channel();
        let server = Arc::new(Server {
            peers: Mutex::new(Vec::new()),
            on_message: Box::new(move |_, kind, message| say.send((kind.to_string(), message)).unwrap()),
            on_trouble: Box::new(move |text| warn.send(text).unwrap()),
            next_id: AtomicU64::new(1),
        });
        let serving = server.clone();
        let thread = std::thread::Builder::new().stack_size(CLIENT_STACK).spawn(move || serving.serve(pipe)).unwrap();
        Session { server, client, heard, trouble, thread }
    }

    impl Session {
        fn write(&mut self, bytes: impl AsRef<[u8]>) {
            self.client.write_all(bytes.as_ref()).unwrap();
        }

        fn next(&self) -> (String, Value) {
            self.heard.recv_timeout(WAIT).expect("a message")
        }

        /// The client hangs up: everything it sent has been dealt with after
        /// this, and the server's thread is over.
        fn hang_up(self) -> Result<Vec<(String, Value)>, String> {
            drop(self.client);
            self.thread.join().unwrap();
            assert!(self.server.kinds().is_empty());
            match self.trouble.try_recv() {
                Ok(trouble) => Err(trouble),
                Err(_) => Ok(self.heard.try_iter().collect()),
            }
        }
    }

    fn peer(topics: &[&str]) -> Arc<Peer> {
        let topics = Mutex::new(topics.iter().map(|t| t.to_string()).collect());
        Arc::new(Peer { id: 1, kind: Mutex::new(String::from("unknown")), topics, outbox: Mutex::new(VecDeque::new()), wake: event().unwrap() })
    }

    #[test]
    fn lines_that_arent_json_are_passed_over_and_the_client_stays() {
        let mut s = session();
        s.write(b"not json\n{\"op\":\n}\n\n\xFF\xFE\x00\n{\"op\":\"after\"}\n");
        assert_eq!(s.next().1, json!({ "op": "after" }));
        assert_eq!(s.hang_up(), Ok(Vec::new()));
    }

    #[test]
    fn a_line_can_arrive_in_pieces() {
        let mut s = session();
        for piece in ["{\"op\"", ":\"pie", "ces\"}", "\n"] {
            s.write(piece);
            s.client.flush().unwrap();
        }
        assert_eq!(s.next().1, json!({ "op": "pieces" }));
    }

    #[test]
    fn lines_in_one_write_keep_their_order() {
        let mut s = session();
        s.write("{\"n\":1}\n{\"n\":2}\r\n{\"n\":3}\n");
        let heard: Vec<_> = (0..3).map(|_| s.next().1["n"].as_i64()).collect();
        assert_eq!(heard, [Some(1), Some(2), Some(3)]);
    }

    #[test]
    fn a_last_line_with_no_newline_is_never_acted_on() {
        let mut s = session();
        s.write("{\"op\":\"first\"}\n{\"op\":\"quit\"}");
        assert_eq!(s.next().1, json!({ "op": "first" }));
        assert_eq!(s.hang_up(), Ok(Vec::new()));
    }

    #[test]
    fn a_line_with_no_end_gets_the_client_dropped() {
        let mut s = session();
        // The write fails part of the way once the server has hung up.
        let _ = s.client.write_all(&vec![b'x'; MOST_IN_A_LINE + 64 * 1024]);
        let trouble = s.trouble.recv_timeout(WAIT).expect("trouble in the log");
        assert!(trouble.contains("too long"), "{trouble}");
        let Session { server, thread, .. } = s;
        thread.join().unwrap();
        assert!(server.kinds().is_empty());
    }

    #[test]
    fn a_long_line_within_the_limit_gets_through() {
        let mut s = session();
        let text = "x".repeat(MOST_IN_A_LINE - 64);
        s.write(format!("{{\"text\":\"{text}\"}}\n"));
        assert_eq!(s.next().1["text"].as_str().map(str::len), Some(text.len()));
    }

    #[test]
    fn nesting_too_deep_is_refused_without_harm_to_the_stack() {
        let mut s = session();
        for depth in [129, 10_000, 200_000] {
            s.write("[".repeat(depth) + &"]".repeat(depth) + "\n");
            s.write("{\"a\":".repeat(depth) + "1" + &"}".repeat(depth) + "\n");
        }
        // Never closed, too: a parser mustn't run away on that either.
        s.write("[".repeat(100_000) + "\n");
        s.write("{\"op\":\"after\"}\n");
        assert_eq!(s.next().1, json!({ "op": "after" }));
    }

    #[test]
    fn nesting_up_to_the_limit_fits_on_a_clients_stack() {
        let mut s = session();
        s.write("[".repeat(127) + &"]".repeat(127) + "\n");
        let (_, mut value) = s.next();
        let mut depth = 0;
        while let Value::Array(mut inner) = value {
            value = inner.pop().unwrap_or(Value::Null);
            depth += 1;
        }
        assert_eq!(depth, 127);
    }

    #[test]
    fn json_that_isnt_an_object_reaches_the_app_to_ignore() {
        let mut s = session();
        s.write("5\nnull\n[1]\n\"text\"\n");
        let heard: Vec<_> = (0..4).map(|_| s.next().1).collect();
        assert_eq!(heard, [json!(5), Value::Null, json!([1]), json!("text")]);
    }

    #[test]
    fn hello_names_the_client_and_is_kept_from_the_app() {
        let mut s = session();
        s.write("{\"op\":\"hello\",\"client\":\"settings\"}\n{\"op\":\"status\"}\n");
        assert_eq!(s.next().0, "settings");
        assert_eq!(s.server.kinds(), ["settings"]);
        assert_eq!(s.hang_up(), Ok(Vec::new()));
    }

    #[test]
    fn a_bad_hello_changes_nothing() {
        let mut s = session();
        s.write("{\"op\":\"hello\"}\n{\"op\":\"hello\",\"client\":5}\n{\"op\":\"status\"}\n");
        assert_eq!(s.next().0, "unknown");
    }

    #[test]
    fn an_op_of_the_wrong_type_is_left_to_the_app() {
        let mut s = session();
        s.write("{\"op\":5}\n");
        assert_eq!(s.next().1, json!({ "op": 5 }));
    }

    #[test]
    fn a_bad_subscribe_is_ignored_and_a_mixed_one_takes_the_good_topics() {
        let server = quiet_server();
        let peer = peer(&[]);
        for bad in [json!({ "op": "subscribe" }), json!({ "op": "subscribe", "topics": "trace" }), json!({ "op": "subscribe", "topics": 5 })] {
            server.handle(&peer, bad);
        }
        assert!(peer.topics.lock().unwrap().is_empty());
        server.handle(&peer, json!({ "op": "subscribe", "topics": [1, "status", null, ["input"]] }));
        assert_eq!(*peer.topics.lock().unwrap(), HashSet::from(["status".to_string()]));
    }

    #[test]
    fn a_subscriber_hears_what_it_asked_for_and_not_the_rest() {
        let mut s = session();
        s.write("{\"op\":\"subscribe\",\"topics\":[\"status\"]}\n{\"op\":\"synced\"}\n");
        s.next();
        s.server.broadcast("input", &json!({ "topic": "input" }));
        s.server.broadcast("status", &json!({ "topic": "status" }));
        let mut line = String::new();
        BufReader::new(&s.client).read_line(&mut line).unwrap();
        assert_eq!(line, "{\"topic\":\"status\"}\n");
    }

    #[test]
    fn a_client_that_stops_reading_cant_grow_the_outbox_for_ever() {
        let peer = peer(&[]);
        for _ in 0..600 {
            push(&peer, b"line\n".to_vec());
        }
        assert_eq!(peer.outbox.lock().unwrap().len(), 512);
    }

    #[test]
    fn nothing_finished_means_no_lines() {
        let mut pending = Vec::new();
        assert_eq!(take_lines(&mut pending), Some(Vec::new()));
        pending.extend_from_slice(b"\n\n");
        assert_eq!(take_lines(&mut pending), Some(vec![b"\n".to_vec(), b"\n".to_vec()]));
        assert!(pending.is_empty());
    }

    #[test]
    fn a_topic_has_subscribers_once_someone_asks_for_it() {
        let server = quiet_server();
        assert!(!server.has_subscribers("trace"));
        let topics = Mutex::new(HashSet::from(["input".to_string()]));
        let peer = Peer { id: 1, kind: Mutex::new(String::new()), topics, outbox: Mutex::new(VecDeque::new()), wake: event().unwrap() };
        server.peers.lock().unwrap().push(Arc::new(peer));
        assert!(!server.has_subscribers("trace"));
        assert!(server.has_subscribers("input"));
    }

    #[test]
    fn whole_lines_come_out_and_the_rest_waits() {
        let mut pending = b"one\ntwo\nthr".to_vec();
        assert_eq!(take_lines(&mut pending), Some(vec![b"one\n".to_vec(), b"two\n".to_vec()]));
        assert_eq!(pending, b"thr");
    }

    #[test]
    fn a_line_with_no_end_is_refused() {
        let mut pending = vec![b'x'; MOST_IN_A_LINE];
        assert_eq!(take_lines(&mut pending), Some(Vec::new()));
        pending.push(b'x');
        assert_eq!(take_lines(&mut pending), None);
    }
}
