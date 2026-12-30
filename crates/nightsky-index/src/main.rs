//! Project Night Sky's file finder: files and folders on this PC's drives by name.
//!
//! The background app starts this as Start opens, asks it in lines of JSON
//! on its input and reads the answers from its output. It ends by itself
//! when nothing has been asked for a while, or when the app goes. With
//! Everything running, that's asked instead and no index is made.
//!
//! In: `{"do":"find","id":1,"text":"budget"}`, `{"do":"fresh"}` (catch up
//! now), `{"do":"off","folders":[…]}`. Out: `{"said":"found","id":1,
//! "list":[[path, folder, score],…]}`, `{"said":"ready","count":n}`.

#![windows_subsystem = "windows"]

mod disk;
mod everything;
mod index;
mod quiet;
mod rules;

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use serde_json::{Value, json};

use index::Index;
use rules::Rules;

/// Nothing asked for this long, and it ends.
const IDLE: Duration = Duration::from_secs(5 * 60);
/// Found for each line typed, at most: Start puts them in order with how
/// often you've opened them, and shows a few.
const MOST: usize = 40;

enum In {
    Find { id: u64, text: String },
    Fresh,
    Off(Vec<String>),
    Gone,
}

fn parse(line: &str) -> Option<In> {
    let v: Value = serde_json::from_str(line).ok()?;
    Some(match v["do"].as_str()? {
        "find" => In::Find { id: v["id"].as_u64()?, text: v["text"].as_str()?.into() },
        "fresh" => In::Fresh,
        "off" => In::Off(v["folders"].as_array()?.iter().filter_map(|f| f.as_str().map(str::to_string)).collect()),
        _ => return None,
    })
}

/// One line out. False when nobody reads any more.
fn say(v: &Value) -> bool {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{v}").and_then(|()| out.flush()).is_ok()
}

/// `%LOCALAPPDATA%\Project Night Sky\files`, or the folder named after `--data`.
fn data_dir() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == "--data") {
        return args.next().map(PathBuf::from);
    }
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Project Night Sky").join("files"))
}

fn main() {
    let Some(dir) = data_dir() else { std::process::exit(2) };
    let index = Arc::new(Index::open(dir, Rules::here(&[])));
    let (tx, rx) = mpsc::channel::<In>();
    // The line last typed: a search for an older one leaves off.
    let newest = Arc::new(AtomicU64::new(0));
    let leave_off = Arc::new(AtomicBool::new(false));
    {
        let (newest, leave_off) = (newest.clone(), leave_off.clone());
        let _ = std::thread::Builder::new().name("nightsky-index-listen".into()).spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                let Some(said) = parse(&line) else { continue };
                if let In::Find { id, .. } = said {
                    newest.store(id, Ordering::Release);
                    leave_off.store(true, Ordering::Release);
                }
                if tx.send(said).is_err() {
                    return;
                }
            }
            let _ = tx.send(In::Gone);
        });
    }
    // Catching up and walking, one at a time, on a thread of their own.
    let (wake, woken) = mpsc::sync_channel::<()>(1);
    let working = Arc::new(AtomicBool::new(false));
    // Everything runs but gives no answer (it may have more rights than
    // Project Night Sky): Project Night Sky's own list is kept after all.
    let refused = Arc::new(AtomicBool::new(false));
    {
        let (index, working, refused) = (index.clone(), working.clone(), refused.clone());
        let _ = std::thread::Builder::new().name("nightsky-index-keep".into()).spawn(move || {
            while woken.recv().is_ok() {
                if (!everything::running() || refused.load(Ordering::Acquire)) && !(quiet::saving() && index.len().is_none()) {
                    index.freshen(&disk::drives());
                    say(&json!({ "said": "ready", "count": index.len() }));
                }
                working.store(false, Ordering::Release);
            }
        });
    }
    let freshen = || {
        if wake.try_send(()).is_ok() {
            working.store(true, Ordering::Release);
        }
    };
    let mut off: Vec<String> = Vec::new();
    let mut theirs = everything::Everything::new();
    loop {
        match rx.recv_timeout(IDLE) {
            Ok(In::Find { id, text }) => {
                if id != newest.load(Ordering::Acquire) {
                    continue;
                }
                leave_off.store(false, Ordering::Release);
                let asks = everything::running();
                let by_everything = theirs.as_mut().filter(|_| asks).and_then(|e| e.find(&text, MOST, &Rules::here(&off)));
                // No list yet, and why there isn't.
                let waits = (by_everything.is_none() && index.len().is_none()).then(|| if quiet::saving() { "battery" } else { "first" });
                let no = asks && by_everything.is_none();
                if refused.swap(no, Ordering::AcqRel) != no && no {
                    freshen();
                }
                let found = by_everything.unwrap_or_else(|| index.find(&text, MOST, &leave_off));
                // More was typed meanwhile: its own answer is next.
                if id != newest.load(Ordering::Acquire) {
                    continue;
                }
                let list: Vec<Value> = found.into_iter().map(|f| json!([f.path, f.folder, f.score])).collect();
                if !say(&json!({ "said": "found", "id": id, "list": list, "waits": waits })) {
                    break;
                }
            }
            Ok(In::Fresh) => freshen(),
            Ok(In::Off(folders)) => {
                if folders != off {
                    off = folders;
                    index.set_rules(Rules::here(&off));
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) if working.load(Ordering::Acquire) => {}
            Ok(In::Gone) | Err(_) => break,
        }
    }
    index.stop.store(true, Ordering::Release);
    // A file half written is only a `.part`: nothing to wait for.
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_read() {
        assert!(matches!(parse(r#"{"do":"find","id":3,"text":"a b"}"#), Some(In::Find { id: 3, text }) if text == "a b"));
        assert!(matches!(parse(r#"{"do":"fresh"}"#), Some(In::Fresh)));
        assert!(matches!(parse(r#"{"do":"off","folders":["E:\\Games"]}"#), Some(In::Off(f)) if f == ["E:\\Games"]));
        assert!(parse("nonsense").is_none() && parse(r#"{"do":"dance"}"#).is_none());
    }
}
