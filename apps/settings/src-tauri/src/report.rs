//! The report Help copies, to paste where you ask for help. People paste it in
//! public, so it says what happened and which program was in front, and leaves
//! out window titles, web addresses, what notices said, your city, your account's
//! folder and your devices' names.

use serde_json::Value;

/// How much of the log it carries.
const LINES: usize = 300;
const LEFT_OUT: &str = "(left out)";
/// A log line starts with its time: "2026-01-31 09:15:00.250 ".
const STAMP: &str = "0000-00-00 00:00:00.000 ";

/// The whole report. `home` is your account's folder.
pub fn write(windows: &str, status: Result<Value, String>, log: &str, home: &str) -> String {
    let status = status.map_or_else(|e| clean(&e, home), |s| of_status(s, home).to_string());
    format!("Project Night Sky {}\nWindows {windows}\nStatus {status}\n\n{}\n", env!("CARGO_PKG_VERSION"), of_log(log, home))
}

/// The status, with the window in front as its program alone.
fn of_status(mut status: Value, home: &str) -> Value {
    if let Some(focus) = status.get_mut("focus").and_then(Value::as_object_mut) {
        focus.retain(|k, _| k == "exe");
    }
    if let Some(weather) = status.pointer_mut("/desk/weather").and_then(Value::as_object_mut) {
        weather.remove("place");
    }
    clean_all(&mut status, home);
    status
}

fn clean_all(value: &mut Value, home: &str) {
    match value {
        Value::String(s) => *s = clean(s, home),
        Value::Array(list) => list.iter_mut().for_each(|v| clean_all(v, home)),
        Value::Object(map) => map.values_mut().for_each(|v| clean_all(v, home)),
        _ => {}
    }
}

/// The log's last lines. A line that isn't stamped goes on from the one before,
/// so it's left out with it.
fn of_log(log: &str, home: &str) -> String {
    let names = device_names(log);
    let log = nightsky_win::audio_log::without_names(log);
    let mut out: Vec<String> = Vec::new();
    let mut keeping = false;
    for line in log.lines() {
        if let Some((stamp, message)) = message(line) {
            let (message, whole) = said(message);
            keeping = whole;
            out.push(format!("{stamp}{message}"));
        } else if keeping {
            out.push(line.to_string());
        }
    }
    let recent = clean(&out[out.len().saturating_sub(LINES)..].join("\n"), home);
    names.iter().fold(recent, |text, name| text.replace(name.as_str(), "a device"))
}

/// A stamped line, cut after its time and level.
fn message(line: &str) -> Option<(&str, &str)> {
    let stamped = line.len() > STAMP.len() && line.bytes().zip(STAMP.bytes()).all(|(b, s)| if s == b'0' { b.is_ascii_digit() } else { b == s });
    let level = STAMP.len() + "INFO  ".len();
    (stamped && line.is_char_boundary(level)).then(|| line.split_at(level))
}

/// What a line may say, and whether that's all of it. Notices, mods and scripts
/// put words of their own in the log, and those can be anything.
fn said(message: &str) -> (String, bool) {
    if message.starts_with("volume key from ") {
        return ("volume key from a device".into(), false);
    }
    let own_words = ["notice from ", "mod ", "script "].iter().any(|p| message.starts_with(p));
    match message.split_once(": ") {
        Some((who, _)) if own_words => (format!("{who}: {LEFT_OUT}"), false),
        _ => (message.to_string(), true),
    }
}

/// The names the log marks as devices'. Some lines have them unmarked.
fn device_names(log: &str) -> Vec<String> {
    let mut names: Vec<String> = log.split('\u{2039}').skip(1).filter_map(|s| s.split_once('\u{203A}')).map(|(name, _)| name.to_string()).filter(|n| n.chars().count() > 2).collect();
    // The longest first: one name can start another.
    names.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    names.dedup();
    names
}

/// Text with web addresses and your account's folder taken out.
fn clean(text: &str, home: &str) -> String {
    without_home(&without_addresses(text), home)
}

fn without_addresses(text: &str) -> String {
    let ends = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`' | '|');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = [rest.find("://"), rest.find("www.")].into_iter().flatten().min() {
        // Back over the scheme, "https" or "chrome-extension".
        let start = rest[..at].rfind(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '+' | '-' | '.')).map_or(0, |i| i + rest[i..].chars().next().map_or(1, char::len_utf8));
        let end = rest[at..].find(ends).map_or(rest.len(), |i| at + i);
        out.push_str(&rest[..start]);
        out.push_str("(address)");
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// `C:\Users\<you>` as `%USERPROFILE%`, however it's written.
fn without_home(text: &str, home: &str) -> String {
    let home = home.trim_end_matches(['\\', '/']);
    if home.len() < 4 {
        return text.to_string();
    }
    let forms = [home.replace('\\', "\\\\"), home.to_string(), home.replace('\\', "/")];
    forms.iter().fold(text.to_string(), |text, form| replace_any_case(&text, form, "%USERPROFILE%"))
}

fn replace_any_case(text: &str, from: &str, to: &str) -> String {
    // Lowering only ASCII keeps every byte in its place.
    let (low, from) = (text.to_ascii_lowercase(), from.to_ascii_lowercase());
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(i) = low[at..].find(&from) {
        let end = at + i + from.len();
        out.push_str(&text[at..at + i]);
        // `C:\Users\ann` isn't the start of `C:\Users\annabel`.
        let whole = !text[end..].starts_with(|c: char| c.is_alphanumeric());
        out.push_str(if whole { to } else { &text[at + i..end] });
        at = end;
    }
    out.push_str(&text[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HOME: &str = "C:\\Users\\made.up";

    fn report(status: Value, log: &str) -> String {
        write("99H9", Ok(status), log, HOME)
    }

    #[test]
    fn the_window_in_front_is_only_its_program() {
        let status = json!({ "type": "status", "context": "Browser", "profile": "Zen",
            "focus": { "exe": "zen.exe", "title": "Payslip for March", "url": "bank.example/account" },
            "desk": { "weather": { "place": "Madeupville", "age_min": 4 } }, "scripts": "C:\\Users\\Made.Up\\AppData\\Roaming\\Project Night Sky\\scripts" });
        let said = report(status, "");
        for gone in ["Payslip", "bank.example", "Madeupville", "Made.Up", "title", "url"] {
            assert!(!said.contains(gone), "{gone} is in {said}");
        }
        for kept in ["zen.exe", "Browser", "Zen", "age_min", "%USERPROFILE%\\\\AppData", "Windows 99H9"] {
            assert!(said.contains(kept), "{kept} isn't in {said}");
        }
    }

    #[test]
    fn what_notices_mods_and_scripts_say_stays_here() {
        let log = "a line cut in half with a Secret title\n\
            2026-01-31 09:15:00.250 INFO  notice from hook: Fix the Secret plan done: yes\n\
            and its Secret second line\n\
            2026-01-31 09:15:01.250 INFO  mod focus-chime: in front: Secret letter\n\
            2026-01-31 09:15:02.250 WARN  mod focus-chime (focus): main.luau:3: Secret letter\n\
            2026-01-31 09:15:03.250 WARN  script stepper: no window called Secret letter\n\
            2026-01-31 09:15:04.250 INFO  context: Browser · Zen\n\
            2026-01-31 09:15:05.250 ERROR panicked at src/x.rs:\n\
            index out of bounds\n";
        let said = report(json!({}), log);
        assert!(!said.contains("Secret"), "{said}");
        for kept in [
            "09:15:00.250 INFO  notice from hook: (left out)\n2026",
            "INFO  mod focus-chime: (left out)",
            "WARN  mod focus-chime (focus): (left out)",
            "WARN  script stepper: (left out)",
            "INFO  context: Browser · Zen",
            "ERROR panicked at src/x.rs:\nindex out of bounds",
        ] {
            assert!(said.contains(kept), "{kept} isn't in {said}");
        }
    }

    #[test]
    fn addresses_folders_and_device_names_are_taken_out_of_any_line() {
        let log = "2026-01-31 09:15:00.250 WARN  cli asked to run a bad action: open:https://bank.example/a?b=c isn't one\n\
            2026-01-31 09:15:01.250 WARN  exec:start \"www.bank.example/a\": not found\n\
            2026-01-31 09:15:02.250 INFO  wallpaper: c:/users/MADE.UP/Pictures/lake.jpg wasn't made ahead (é gone)\n\
            2026-01-31 09:15:03.250 INFO  audio: asked to connect \u{2039}Ann's buds\u{203A}\n\
            2026-01-31 09:15:04.250 WARN  audio: Ann's buds didn't answer\n\
            2026-01-31 09:15:05.250 INFO  volume key from \\\\?\\HID#0011223344\n";
        let said = report(json!({}), log);
        for gone in ["bank.example", "MADE.UP", "Ann", "0011223344"] {
            assert!(!said.contains(gone), "{gone} is in {said}");
        }
        for kept in ["bad action: open:(address) isn't one", "start \"(address)\": not found", "%USERPROFILE%/Pictures/lake.jpg", "(é gone)", "connect device 1", "audio: a device didn't answer", "volume key from a device"] {
            assert!(said.contains(kept), "{kept} isn't in {said}");
        }
    }

    #[test]
    fn it_holds_the_last_lines_and_another_accounts_folder_as_it_is() {
        let log: String = (0..400).map(|i| format!("2026-01-31 09:15:00.250 INFO  line {i} C:\\Users\\made.uppity\n")).collect();
        let said = report(json!({}), &log);
        assert!(!said.contains("line 99 ") && said.contains("line 100 ") && said.contains("line 399 C:\\Users\\made.uppity"));
        assert!(write("", Err("Project Night Sky isn't running".into()), "", "").contains("Status Project Night Sky isn't running"));
    }
}
