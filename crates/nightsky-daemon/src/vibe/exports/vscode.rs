//! VS Code's window in Project Night Sky's colours: one key in your settings.json,
//! between two marks. Your text around it is never rewritten, only these
//! lines go in and out, so taking them out gives the file back byte for
//! byte. The editor's own colours stay your VS Code theme's.

use std::path::{Path, PathBuf};

use nightsky_theme::{Scheme, Theme, hex};
use serde_json::{Value, json};

use super::Roots;
use crate::vibe::write_whole;

const KEY: &str = "workbench.colorCustomizations";
const BEGIN: &str = "// Project Night Sky begin: made again when its look changes; turn it off in Project Night Sky's Settings";
const END: &str = "// Project Night Sky end";
/// Larger than any settings file someone wrote.
const MOST: usize = 4 << 20;

/// The real file, through a link if it is one, so the link stays.
fn file(roots: &Roots) -> Result<PathBuf, String> {
    let dir = roots.roaming.join("Code\\User");
    if !dir.is_dir() {
        return Err("VS Code isn't here".into());
    }
    let file = dir.join("settings.json");
    Ok(if file.is_symlink() { std::fs::canonicalize(&file).map_err(|e| e.to_string())? } else { file })
}

fn written(roots: &Roots) -> PathBuf {
    roots.kept.join("vscode.txt")
}

fn read(file: &Path) -> Result<Option<String>, String> {
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("VS Code's settings can't be read: {e}")),
    };
    if bytes.len() > MOST {
        return Err("VS Code's settings are too large, left alone".into());
    }
    String::from_utf8(bytes).map(Some).map_err(|_| "VS Code's settings aren't UTF-8, left alone".into())
}

pub fn write(roots: &Roots, scheme: &Scheme, theme: &Theme) -> Result<(), String> {
    let file = file(roots)?;
    let there = read(&file)?;
    let yours = match &there {
        Some(text) => without(text, &last(roots))?,
        None => "{}\n".into(),
    };
    let section = section(&yours, &colours(scheme, theme))?;
    let now = put_in(&yours, &section)?;
    if there.as_deref() == Some(now.as_str()) {
        return Ok(());
    }
    // Your file as it was before Project Night Sky first wrote in it, kept in case.
    if let Some(text) = there.as_ref().filter(|t| !t.contains(BEGIN)) {
        write_whole(&roots.kept.join("vscode-settings-before.json"), text.as_bytes()).map_err(|e| format!("no copy of VS Code's settings could be kept ({e}), left alone"))?;
    }
    let before = last(roots);
    write_whole(&written(roots), section.as_bytes()).map_err(|e| e.to_string())?;
    write_whole(&file, now.as_bytes()).map_err(|e| {
        // The file still has the lines from before: those are what's remembered.
        let _ = write_whole(&written(roots), before.as_bytes());
        format!("VS Code's settings: {e}")
    })
}

pub fn remove(roots: &Roots) -> Result<(), String> {
    let Ok(file) = file(roots) else { return Ok(()) };
    if let Some(text) = read(&file)? {
        let yours = without(&text, &last(roots))?;
        if yours != text {
            write_whole(&file, yours.as_bytes()).map_err(|e| format!("VS Code's settings: {e}"))?;
        }
    }
    let _ = std::fs::remove_file(written(roots));
    Ok(())
}

/// The lines Project Night Sky last put in.
fn last(roots: &Roots) -> String {
    std::fs::read_to_string(written(roots)).unwrap_or_default()
}

/// `text` without Project Night Sky's part, which must be as Project Night Sky wrote it: but for a
/// comma and settings VS Code put in after it, which stay.
fn without(text: &str, last: &str) -> Result<String, String> {
    if !text.contains(BEGIN) {
        return Ok(text.into());
    }
    if !last.is_empty() && text.matches(last).count() == 0 && text.matches(BEGIN).count() == 1 {
        if let Some(rest) = kept_beside(text, last) {
            return Ok(rest);
        }
    }
    if last.is_empty() || text.matches(last).count() != 1 || text.matches(BEGIN).count() != 1 {
        return Err("Project Night Sky's part of VS Code's settings was changed, left alone. Take out the lines from \"Project Night Sky begin\" to \"Project Night Sky end\" yourself".into());
    }
    Ok(text.replacen(last, "", 1))
}

/// VS Code writes a new setting right after the last one, which can be inside
/// Project Night Sky's marks: the marks and Project Night Sky's own setting go, the rest stays.
fn kept_beside(text: &str, last: &str) -> Option<String> {
    let inside = |s: &str| {
        let from = s.find(BEGIN)? + BEGIN.len();
        let to = from + s[from..].find(END)?;
        Some((from, to))
    };
    let (from, to) = inside(last)?;
    let ours = last[from..to].trim().trim_end_matches(',');
    let (a, b) = inside(text)?;
    let rest = text[a..b].trim_start().strip_prefix(ours)?.trim_start();
    let rest = rest.strip_prefix(',').unwrap_or(rest).trim();
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let before = text[..a - BEGIN.len()].trim_end();
    let after = &text[b + END.len()..];
    let between = if rest.is_empty() { String::new() } else { format!("{eol}    {rest}") };
    let out = format!("{before}{between}{after}");
    Root::of(&out).is_some().then_some(out)
}

/// Project Night Sky's lines, ready to go right after the opening brace of `yours`.
fn section(yours: &str, colours: &Value) -> Result<String, String> {
    let root = Root::of(yours).ok_or("VS Code's settings can't be made out, left alone")?;
    if root.keys.iter().any(|k| k == KEY) {
        return Err(format!("VS Code has colours of your own ({KEY}), left alone"));
    }
    let eol = if yours.contains("\r\n") { "\r\n" } else { "\n" };
    let body = serde_json::to_string_pretty(colours).map_err(|e| e.to_string())?.replace('\n', &format!("{eol}    "));
    let comma = if root.keys.is_empty() { "" } else { "," };
    // Whatever follows the brace on its line must not end up in the mark's comment.
    let after = if yours[root.inside..].starts_with(['\r', '\n']) { "" } else { eol };
    Ok(format!("{eol}    {BEGIN}{eol}    \"{KEY}\": {body}{comma}{eol}    {END}{after}"))
}

fn put_in(yours: &str, section: &str) -> Result<String, String> {
    let at = Root::of(yours).ok_or("VS Code's settings can't be made out, left alone")?.inside;
    Ok(format!("{}{section}{}", &yours[..at], &yours[at..]))
}

/// The outermost object of a JSON file with comments: where its inside starts,
/// and its own keys.
struct Root {
    inside: usize,
    keys: Vec<String>,
}

impl Root {
    /// `None` unless the text is one object, closed, and nothing after it.
    fn of(text: &str) -> Option<Self> {
        let b = text.as_bytes();
        let mut i = if text.starts_with('\u{FEFF}') { 3 } else { 0 };
        let (mut inside, mut keys, mut open) = (None, Vec::new(), Vec::new());
        // The last string at the top, which a colon makes a key.
        let mut word: Option<String> = None;
        let mut closed = false;
        while i < b.len() {
            match b[i] {
                b' ' | b'\t' | b'\r' | b'\n' => i += 1,
                b'/' if b.get(i + 1) == Some(&b'/') => i = text[i..].find('\n').map_or(b.len(), |n| i + n),
                b'/' if b.get(i + 1) == Some(&b'*') => i += text[i + 2..].find("*/")? + 4,
                _ if closed => return None,
                b'"' => {
                    let start = i;
                    i += 1;
                    while *b.get(i)? != b'"' {
                        if b[i] == b'\n' {
                            return None;
                        }
                        i += if b[i] == b'\\' { 2 } else { 1 };
                    }
                    i += 1;
                    inside?;
                    if open.len() == 1 {
                        word = serde_json::from_str(text.get(start..i)?).ok();
                    }
                }
                c @ (b'{' | b'[') => {
                    if inside.is_none() {
                        if c != b'{' {
                            return None;
                        }
                        inside = Some(i + 1);
                    }
                    open.push(c);
                    i += 1;
                }
                c @ (b'}' | b']') => {
                    if open.pop()? != (if c == b'}' { b'{' } else { b'[' }) {
                        return None;
                    }
                    closed = open.is_empty();
                    i += 1;
                }
                c => {
                    inside?;
                    if open.len() == 1 && c == b':' {
                        keys.extend(word.take());
                    }
                    i += 1;
                }
            }
        }
        closed.then_some(Self { inside: inside?, keys })
    }
}

/// The window around the editor, and the terminal. Each colour comes with
/// the one it's read on, so it holds over a light VS Code theme or a dark one.
fn colours(s: &Scheme, t: &Theme) -> Value {
    let (bg, ink, soft, raised) = (hex(t.panel), hex(t.ink), hex(t.soft), hex(t.bezel_shade));
    let (signal, hot, hot_ink, line) = (hex(t.signal), hex(t.hot_shade), hex(t.hot_ink), hex(t.line));
    let mut v = json!({
        "titleBar.activeBackground": bg, "titleBar.activeForeground": ink,
        "titleBar.inactiveBackground": bg, "titleBar.inactiveForeground": soft,
        "activityBar.background": bg, "activityBar.foreground": ink, "activityBar.inactiveForeground": soft,
        "activityBar.activeBorder": signal, "activityBarBadge.background": hot, "activityBarBadge.foreground": hot_ink,
        "sideBar.background": bg, "sideBar.foreground": ink, "sideBarTitle.foreground": soft,
        "sideBarSectionHeader.background": raised, "sideBarSectionHeader.foreground": soft,
        "list.activeSelectionBackground": hot, "list.activeSelectionForeground": hot_ink,
        "list.inactiveSelectionBackground": raised, "list.inactiveSelectionForeground": soft,
        "statusBar.background": bg, "statusBar.foreground": soft, "statusBar.border": line,
        "panel.background": bg, "panelTitle.activeForeground": ink, "panelTitle.inactiveForeground": soft, "panelTitle.activeBorder": signal,
        "terminal.background": hex(s.background), "terminal.foreground": hex(s.foreground),
        "terminalCursor.foreground": hex(s.cursor), "terminal.selectionBackground": hex(s.selection),
        "gitDecoration.modifiedResourceForeground": hex(s.colours[3]), "gitDecoration.untrackedResourceForeground": hex(s.colours[2]),
        "gitDecoration.deletedResourceForeground": hex(s.colours[1]), "gitDecoration.ignoredResourceForeground": hex(s.colours[8]),
    });
    for (i, name) in ["Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White"].iter().enumerate() {
        v[format!("terminal.ansi{name}")] = json!(hex(s.colours[i]));
        v[format!("terminal.ansiBright{name}")] = json!(hex(s.colours[i + 8]));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::super::tests::World;
    use super::*;

    fn world(name: &str, settings: Option<&str>) -> (World, PathBuf) {
        let w = World::new(name);
        let dir = w.0.roaming.join("Code\\User");
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(text) = settings {
            std::fs::write(dir.join("settings.json"), text).unwrap();
        }
        (w, dir.join("settings.json"))
    }

    fn out(w: &World, theme: &str) -> Result<(), String> {
        let t = nightsky_theme::by_id(theme);
        write(&w.0, &t.scheme(), &t)
    }

    /// The file as VS Code reads it: comments and trailing commas gone.
    fn value(text: &str) -> Value {
        let lines: Vec<&str> = text.trim_start_matches('\u{FEFF}').lines().map(|l| l.split("// ").next().unwrap_or("")).collect();
        let mut s = lines.join("\n").replace("/* a */", "");
        while let Some(at) = s.match_indices(',').map(|(i, _)| i).find(|i| s[i + 1..].trim_start().starts_with(['}', ']'])) {
            s.remove(at);
        }
        serde_json::from_str(&s).unwrap_or_else(|e| panic!("{e}\n{s}"))
    }

    #[test]
    fn your_file_comes_back_byte_for_byte_whatever_its_shape() {
        let shapes = [
            "{}",
            "{}\n",
            "{ }",
            "{\n}\n",
            "{\"a\":1}",
            "{\r\n\t\"a\": \"}//\\\"\",\r\n}\r\n",
            "\u{FEFF}// top\n{ // why\n  \"a\": [1, {\"workbench.colorCustomizations\": 2}]\n}\n// end",
            "/* a */ {\"b\": \"workbench.colorCustomizations\"}",
        ];
        for (i, yours) in shapes.iter().enumerate() {
            let (w, file) = world(&format!("shape{i}"), Some(yours));
            out(&w, "graphite").unwrap();
            let once = std::fs::read_to_string(&file).unwrap();
            let v = value(&once);
            assert!(v[KEY]["terminal.ansiBrightMagenta"].is_string(), "{once}");
            assert_eq!(v.as_object().unwrap().len(), value(yours).as_object().unwrap().len() + 1);
            assert_eq!(once.contains("\r\n"), yours.contains("\r\n"), "its line ends stay");
            out(&w, "graphite").unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), once);
            out(&w, "washi").unwrap();
            assert_ne!(std::fs::read_to_string(&file).unwrap(), once);
            assert_eq!(std::fs::read_to_string(w.0.kept.join("vscode-settings-before.json")).unwrap(), **yours);
            remove(&w.0).unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), **yours, "shape {i}");
        }
    }

    #[test]
    fn what_you_change_around_it_stays() {
        let (w, file) = world("around", Some("{\n  \"a\": 1\n}\n"));
        out(&w, "graphite").unwrap();
        let text = std::fs::read_to_string(&file).unwrap().replace("\"a\": 1", "\"a\": 2,\n  \"b\": 3");
        std::fs::write(&file, text).unwrap();
        out(&w, "washi").unwrap();
        remove(&w.0).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\n  \"a\": 2,\n  \"b\": 3\n}\n");
    }

    /// VS Code puts a new setting right after the last one: inside the marks,
    /// when Project Night Sky's is the only one.
    #[test]
    fn a_setting_vs_code_put_inside_the_marks_stays() {
        for eol in ["\n", "\r\n"] {
            let yours = format!("{{{eol}}}{eol}");
            let section = section(&yours, &serde_json::json!({ "a": "#112233" })).unwrap();
            let there = put_in(&yours, &section).unwrap();
            let close = there.rfind(END).unwrap();
            let end = there[..close].trim_end().len();
            let added = format!("{},{eol}    \"editor.fontSize\": 14{}", &there[..end], &there[end..]);
            let back = without(&added, &section).unwrap();
            assert_eq!(back, format!("{{{eol}    \"editor.fontSize\": 14{eol}}}{eol}"));
            let comma = format!("{},{}", &there[..end], &there[end..]);
            assert_eq!(without(&comma, &section).unwrap(), yours);
            let changed = added.replace("#112233", "#445566");
            assert!(without(&changed, &section).is_err(), "its own lines changed: left alone");
        }
    }

    #[test]
    fn it_leaves_alone_what_it_cant_be_sure_of() {
        let unsure = [
            ("{\"workbench.colorCustomizations\": {\"a\": \"#fff\"}}", "of your own"),
            ("{\"workbench\\u002ecolorCustomizations\": {}}", "of your own"),
            ("{\"a\": 1", "made out"),
            ("[1]", "made out"),
            ("", "made out"),
            ("{} {}", "made out"),
        ];
        for (i, (yours, why)) in unsure.into_iter().enumerate() {
            let (w, file) = world(&format!("unsure{i}"), Some(yours));
            let e = out(&w, "graphite").unwrap_err();
            assert!(e.contains(why), "{yours}: {e}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), yours);
        }
        // Its own lines, changed by hand.
        let (w, file) = world("edited", Some("{}"));
        out(&w, "graphite").unwrap();
        let edited = std::fs::read_to_string(&file).unwrap().replace("titleBar.activeBackground", "titleBar.border");
        std::fs::write(&file, &edited).unwrap();
        assert!(out(&w, "washi").is_err() && remove(&w.0).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), edited);
        // No VS Code at all.
        assert!(out(&World::new("none"), "graphite").unwrap_err().contains("isn't here"));
    }

    #[test]
    fn with_no_settings_yet_it_makes_the_file() {
        let (w, file) = world("new", None);
        out(&w, "graphite").unwrap();
        assert!(value(&std::fs::read_to_string(&file).unwrap())[KEY].is_object());
        remove(&w.0).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}\n");
    }
}
