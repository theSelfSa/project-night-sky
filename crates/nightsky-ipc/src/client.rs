//! Client side: open the pipe, send JSON lines, read JSON lines.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};

use serde_json::Value;

use crate::pipe_name;

/// One connection to the background app. Reads and writes block; use one
/// connection for listening and another for sending when both are needed.
pub struct Client {
    writer: File,
    reader: BufReader<File>,
}

impl Client {
    /// Connects and introduces itself as `kind` (e.g. "settings", "vscode").
    pub fn connect(kind: &str) -> io::Result<Self> {
        let file = open()?;
        let reader = BufReader::new(file.try_clone()?);
        let mut client = Self { writer: file, reader };
        client.send(&serde_json::json!({ "op": "hello", "client": kind }))?;
        Ok(client)
    }

    pub fn send(&mut self, message: &Value) -> io::Result<()> {
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        self.writer.write_all(&line)
    }

    /// Next message; `Ok(None)` when the background app closed the channel.
    pub fn recv(&mut self) -> io::Result<Option<Value>> {
        let mut line = String::new();
        loop {
            line.clear();
            if self.reader.read_line(&mut line)? == 0 {
                return Ok(None);
            }
            if let Ok(value) = serde_json::from_str(line.trim()) {
                return Ok(Some(value));
            }
        }
    }
}

/// Opens the pipe. The background app keeps one free instance; when another
/// client just took it, wait for the next one instead of failing.
fn open() -> io::Result<File> {
    use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;
    use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
    let pipe = pipe_name();
    let name: Vec<u16> = pipe.encode_utf16().chain(Some(0)).collect();
    let mut tries = 0;
    loop {
        match OpenOptions::new().read(true).write(true).open(&pipe) {
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && tries < 5 => {
                tries += 1;
                // SAFETY: waits on a NUL-terminated name we own.
                unsafe { WaitNamedPipeW(name.as_ptr(), 1000) };
            }
            other => return other,
        }
    }
}