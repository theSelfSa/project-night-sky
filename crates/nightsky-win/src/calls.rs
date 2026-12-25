//! Incoming calls, from notifications.
//!
//! An app shows an incoming call as a toast with `scenario="incomingCall"`
//! (Microsoft's toast schema: shown in the call format, staying until it's
//! answered, with a looping ringtone). Windows' notification listener gives a
//! notification's app and text, but not its scenario, tag or buttons. Windows
//! keeps each toast's XML in the signed-in user's notification store
//! (`%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db`, SQLite),
//! so the scenario is read there, read-only, and only for notifications the
//! listener gave (the ones you let Project Night Sky read). The store isn't documented:
//! when it can't be read or looks different, nothing is taken for a call.

use std::ffi::{CString, c_char, c_int, c_void};
use std::path::PathBuf;
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::core::HSTRING;

use crate::system::Note;

/// A call ringing now: its notification, and the lines it shows (who's
/// calling, and how).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ring {
    pub id: u32,
    /// The app's name, as Windows shows it.
    pub app: String,
    /// Its app id, to open it as clicking the notification does.
    pub app_id: String,
    pub lines: Vec<String>,
}

/// A toast as the store keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stored {
    id: u32,
    /// The app it's from, by its app id.
    app_id: String,
    xml: String,
}

/// The `scenario` of a toast's XML, if it has one.
fn scenario(xml: &str) -> Option<&str> {
    let start = xml.find("<toast")?;
    let tag = &xml[start..start + xml[start..].find('>')?];
    let at = tag.find("scenario=")? + "scenario=".len();
    let quote = tag[at..].chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let value = &tag[at + 1..];
    Some(&value[..value.find(quote)?])
}

/// Whether a toast is an incoming call by what the app said of it.
fn rings(xml: &str) -> bool {
    scenario(xml).is_some_and(|s| s.eq_ignore_ascii_case("incomingCall"))
}

/// The words of each `<text>` in a toast, in order, as they show.
fn texts(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(at) = rest.find("<text") {
        rest = &rest[at + "<text".len()..];
        // `<text>` or `<text ...>`, not `<textBox`.
        if !rest.starts_with(['>', ' ', '\t', '\r', '\n', '/']) {
            continue;
        }
        let Some(open) = rest.find('>') else { break };
        if rest[..open].ends_with('/') {
            rest = &rest[open + 1..];
            continue;
        }
        rest = &rest[open + 1..];
        let Some(close) = rest.find("</text>") else { break };
        out.push(unescape(&rest[..close]).trim().to_string());
        rest = &rest[close..];
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

/// The calls among the listener's notifications: each one the store has as
/// an incoming call, from the same app, found by its id, or by its words
/// (the listener's id isn't documented to be the store's).
fn ringing_in(notes: &[Note], stored: &[Stored]) -> Vec<Ring> {
    notes
        .iter()
        .filter(|n| !n.app_id.is_empty())
        .filter(|n| {
            stored.iter().filter(|s| s.app_id.eq_ignore_ascii_case(&n.app_id) && rings(&s.xml)).any(|s| {
                let words = texts(&s.xml);
                s.id == n.id || (words.first().is_some_and(|t| *t == n.title.trim()) && words.get(1).map_or("", String::as_str) == n.text.trim())
            })
        })
        .map(|n| Ring { id: n.id, app: n.app.clone(), app_id: n.app_id.clone(), lines: [n.title.trim(), n.text.trim()].into_iter().filter(|l| !l.is_empty()).map(str::to_string).collect() })
        .collect()
}

/// Calls ringing now. `None` when the listener can't be read (you haven't
/// let it, or it failed); an empty list when nothing rings or the store
/// can't be read.
pub fn ringing() -> Option<Vec<Ring>> {
    Some(ringing_among(&crate::system::toasts()?))
}

fn ringing_among(notes: &[Note]) -> Vec<Ring> {
    if notes.is_empty() { Vec::new() } else { ringing_in(notes, &store().unwrap_or_default()) }
}

/// Told of what's waiting; `None` while it isn't wanted.
pub type Hears = Box<dyn FnMut(Option<&[Note]>) + Send>;

/// Someone else who hears the notifications as they change (sign-in codes),
/// so that the store is watched once and they're read once.
pub struct Ear {
    pub wanted: Box<dyn Fn() -> bool + Send>,
    pub heard: Hears,
}

fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\Windows\Notifications"))
}

// Windows' own SQLite (System32\winsqlite3.dll), so nothing is added to Project Night Sky.
#[link(name = "winsqlite3", kind = "raw-dylib")]
unsafe extern "system" {
    fn sqlite3_open_v2(filename: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_prepare_v2(db: *mut c_void, sql: *const c_char, bytes: c_int, stmt: *mut *mut c_void, tail: *mut *const c_char) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_int64(stmt: *mut c_void, column: c_int) -> i64;
    fn sqlite3_column_text(stmt: *mut c_void, column: c_int) -> *const u8;
    fn sqlite3_column_blob(stmt: *mut c_void, column: c_int) -> *const c_void;
    fn sqlite3_column_bytes(stmt: *mut c_void, column: c_int) -> c_int;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
}

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_OPEN_READONLY: c_int = 0x1;
/// The most toasts read in one look, and the most of one toast's XML.
const MOST_TOASTS: usize = 500;
const MOST_XML: usize = 64 << 10;

/// The toasts in the store, read-only.
fn store() -> Option<Vec<Stored>> {
    let path = CString::new(folder()?.join("wpndatabase.db").to_str()?).ok()?;
    let sql = c"SELECT n.Id, h.PrimaryId, n.Payload FROM Notification n JOIN NotificationHandler h ON n.HandlerId = h.RecordId WHERE n.Type = 'toast'";
    let mut db = std::ptr::null_mut();
    // SAFETY: SQLite's own calls on a handle and statement this function opens
    // and closes; each column is copied out before the next step.
    unsafe {
        if sqlite3_open_v2(path.as_ptr(), &mut db, SQLITE_OPEN_READONLY, std::ptr::null()) != SQLITE_OK {
            sqlite3_close(db);
            return None;
        }
        sqlite3_busy_timeout(db, 200);
        let mut stmt = std::ptr::null_mut();
        if sqlite3_prepare_v2(db, sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut()) != SQLITE_OK {
            sqlite3_close(db);
            return None;
        }
        let mut out = Vec::new();
        while out.len() < MOST_TOASTS && sqlite3_step(stmt) == SQLITE_ROW {
            let id = sqlite3_column_int64(stmt, 0) as u32;
            let app = sqlite3_column_text(stmt, 1);
            let app_id = if app.is_null() { String::new() } else { std::ffi::CStr::from_ptr(app.cast()).to_string_lossy().into_owned() };
            let (blob, len) = (sqlite3_column_blob(stmt, 2), sqlite3_column_bytes(stmt, 2).max(0) as usize);
            let xml = if blob.is_null() { String::new() } else { String::from_utf8_lossy(std::slice::from_raw_parts(blob.cast::<u8>(), len.min(MOST_XML))).into_owned() };
            out.push(Stored { id, app_id, xml });
        }
        sqlite3_finalize(stmt);
        sqlite3_close(db);
        Some(out)
    }
}

/// Watches for calls: whenever the store changes (a notification comes or
/// goes) and `wanted()` says so, it looks again, and `on_change` hears the
/// calls ringing when they're not what they were. Nothing is read while
/// `wanted()` is false. `Watch::look` asks for a look now.
pub struct Watch {
    poke: isize,
}

impl Watch {
    pub fn start(wanted: impl Fn() -> bool + Send + 'static, on_change: impl Fn(Vec<Ring>) + Send + 'static, mut ear: Ear) -> Option<Self> {
        let dir = folder()?;
        // SAFETY: an auto-reset event this watch owns for as long as it runs.
        let poke = unsafe { CreateEventW(None, false, false, None) }.ok()?;
        let raw = poke.0 as isize;
        std::thread::Builder::new()
            .name("nightsky-calls".into())
            .spawn(move || {
                let poke = HANDLE(raw as *mut c_void);
                // SAFETY: a change notification on the folder, owned by this thread.
                let Ok(change) = (unsafe { FindFirstChangeNotificationW(&HSTRING::from(dir.as_os_str()), false, FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE) }) else { return };
                let mut last: Vec<Ring> = Vec::new();
                loop {
                    let (calls, others) = (wanted(), (ear.wanted)());
                    let notes = if calls || others { crate::system::toasts() } else { None };
                    if !others {
                        (ear.heard)(None);
                    } else if let Some(notes) = &notes {
                        (ear.heard)(Some(notes));
                    }
                    if calls {
                        let now = ringing_among(notes.as_deref().unwrap_or_default());
                        if now != last {
                            last = now.clone();
                            on_change(now);
                        }
                    } else if !last.is_empty() {
                        last.clear();
                        on_change(Vec::new());
                    }
                    // SAFETY: waits on the two handles this thread holds.
                    let woke = unsafe { WaitForMultipleObjects(&[change, poke], false, INFINITE) };
                    if woke.0 == WAIT_OBJECT_0.0 {
                        // SAFETY: re-arms the change notification it just used.
                        if unsafe { FindNextChangeNotification(change) }.is_err() {
                            break;
                        }
                        // Windows writes the store a few times for one notification.
                        std::thread::sleep(Duration::from_millis(250));
                    } else if woke.0 != WAIT_OBJECT_0.0 + 1 {
                        break;
                    }
                }
                // SAFETY: closes what this thread opened.
                unsafe {
                    let _ = FindCloseChangeNotification(change);
                }
            })
            .ok()?;
        Some(Self { poke: raw })
    }

    /// Looks again now (a setting changed).
    pub fn look(&self) {
        // SAFETY: the event lives as long as the watch's thread, which is as
        // long as Project Night Sky runs: it's never closed.
        let _ = unsafe { SetEvent(HANDLE(self.poke as *mut c_void)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Microsoft's own incoming-call example (the toast content docs), as an app sends it.
    const CALL: &str = r#"<toast scenario="incomingCall" launch="action=answer&amp;callId=938163"><visual><binding template="ToastGeneric"><text hint-callScenarioCenterAlign="true">Andrew Bares</text><text hint-callScenarioCenterAlign="true">Incoming Call - Mobile</text><image hint-crop="circle" src="https://unsplash.it/100?image=883"/></binding></visual><actions><action content="Text reply" arguments="action=textReply&amp;callId=938163"/><action content="Answer" arguments="action=answer&amp;callId=938163"/></actions></toast>"#;
    const MESSAGE: &str = r#"<toast launch="chat=7"><visual><binding template="ToastGeneric"><text>Andrew Bares</text><text>Call me when you're free &amp; we'll talk</text></binding></visual></toast>"#;

    fn note(id: u32, app_id: &str, title: &str, text: &str) -> Note {
        Note { id, app: "WhatsApp".into(), app_id: app_id.into(), title: title.into(), text: text.into(), ..Note::default() }
    }

    #[test]
    fn a_call_is_known_by_its_scenario_not_its_words() {
        assert_eq!(scenario(CALL), Some("incomingCall"));
        assert!(rings(CALL));
        assert!(!rings(MESSAGE), "a message that says call is still a message");
        assert!(!rings(r#"<toast scenario="reminder"><visual/></toast>"#));
        assert!(rings("<toast duration='long' scenario='IncomingCall'>"), "either quote, any case");
        assert!(!rings(r#"<toast><visual><binding><text>scenario="incomingCall"</text></binding></visual></toast>"#), "only the toast's own attribute counts");
        assert_eq!(texts(CALL), ["Andrew Bares", "Incoming Call - Mobile"]);
        assert_eq!(texts(MESSAGE)[1], "Call me when you're free & we'll talk");
        assert_eq!(texts(r#"<text/><textBox id="r"/><text placement="attribution">via Phone</text>"#), ["via Phone"]);
    }

    #[test]
    fn only_a_notification_you_let_it_read_and_the_store_has_as_a_call_rings() {
        let app = "5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App";
        let stored = vec![Stored { id: 41, app_id: app.into(), xml: CALL.into() }, Stored { id: 42, app_id: app.into(), xml: MESSAGE.into() }];
        let call = note(41, app, "Andrew Bares", "Incoming Call - Mobile");
        assert_eq!(ringing_in(std::slice::from_ref(&call), &stored), [Ring { id: 41, app: "WhatsApp".into(), app_id: app.into(), lines: vec!["Andrew Bares".into(), "Incoming Call - Mobile".into()] }]);
        // By its words when the listener's id is another than the store's.
        assert_eq!(ringing_in(&[Note { id: 9001, ..call.clone() }], &stored).len(), 1);
        // The message, though its first line is the same caller.
        assert!(ringing_in(&[note(42, app, "Andrew Bares", "Call me when you're free & we'll talk")], &stored).is_empty());
        // Another app's notification never takes this one's call.
        assert!(ringing_in(&[note(41, "Microsoft.YourPhone_8wekyb3d8bbwe!App", "Andrew Bares", "Incoming Call - Mobile")], &stored).is_empty());
        // A call the listener doesn't give (you didn't let it read) isn't seen.
        assert!(ringing_in(&[], &stored).is_empty());
    }

    /// On a real PC: the store opens read-only through Windows' own SQLite and
    /// reads, and the listener answers. What's in them isn't printed.
    #[test]
    #[ignore = "reads this PC's notification store, read-only"]
    fn the_store_opens_read_only_on_this_pc() {
        let stored = store().expect("the store opens and reads");
        let calls = stored.iter().filter(|s| rings(&s.xml)).count();
        println!("store: {} toasts, {} incoming calls; listener: {:?} notifications", stored.len(), calls, crate::system::toasts().map(|n| n.len()));
        assert!(ringing().is_some(), "the listener answers");
    }
}
