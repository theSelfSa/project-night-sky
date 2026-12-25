//! A path typed into Start's line: which folder it's in so far, and the
//! start of the next name. `C:\`, `~` for your own folder, `%APPDATA%` and
//! `\\server\share\` are paths; anything else is words to search for.

/// The folder typed so far (ending in `\`) and what's typed of the next
/// name; none when the line isn't a path. `var` reads an environment variable.
pub(crate) fn typed(line: &str, var: impl Fn(&str) -> Option<String>) -> Option<(String, String)> {
    let line = line.trim_start().trim_matches('"').replace('/', "\\");
    let path = if let Some(rest) = line.strip_prefix('~') {
        if !(rest.is_empty() || rest.starts_with('\\')) {
            return None;
        }
        format!("{}{rest}", var("USERPROFILE")?.trim_end_matches('\\'))
    } else if let Some(rest) = line.strip_prefix('%') {
        let (name, rest) = rest.split_once('%')?;
        if !(rest.is_empty() || rest.starts_with('\\')) {
            return None;
        }
        format!("{}{rest}", var(name)?.trim_end_matches('\\'))
    } else {
        line
    };
    // Nothing is asked of another PC before its share's name is whole.
    let root = if let Some(rest) = path.strip_prefix("\\\\") {
        let mut parts = rest.splitn(3, '\\');
        let (server, share, _) = (parts.next()?, parts.next()?, parts.next()?);
        if server.is_empty() || share.is_empty() {
            return None;
        }
        2 + server.len() + 1 + share.len()
    } else {
        let b = path.as_bytes();
        if !(b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && b.get(2).is_none_or(|c| *c == b'\\')) {
            return None;
        }
        2
    };
    let path = if path.len() == root { path + "\\" } else { path };
    let cut = path.rfind('\\')? + 1;
    Some((path[..cut].to_string(), path[cut..].to_string()))
}

/// The same, with this PC's own variables.
pub(crate) fn typed_here(line: &str) -> Option<(String, String)> {
    typed(line, |name| std::env::var(name).ok())
}

/// The line one name back, for Ctrl+Backspace: `C:\Users\me` is `C:\Users\`,
/// and that is `C:\`. None when the line isn't a path.
pub(crate) fn back(line: &str) -> Option<String> {
    typed_here(line)?;
    let kept = line.trim_end_matches(['\\', '/']);
    let cut = kept.rfind(['\\', '/']).map_or(0, |i| i + 1);
    Some(line[..cut].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: &str) -> Option<(String, String)> {
        typed(line, |n| match n {
            "USERPROFILE" => Some("C:\\Users\\me".into()),
            "APPDATA" => Some("C:\\Users\\me\\AppData\\Roaming".into()),
            _ => None,
        })
    }

    #[test]
    fn paths_and_words() {
        let is = |line: &str, dir: &str, rest: &str| assert_eq!(at(line), Some((dir.into(), rest.into())), "{line}");
        is("c:", "c:\\", "");
        is("C:\\", "C:\\", "");
        is("C:\\Us", "C:\\", "Us");
        is("e:/work/pro", "e:\\work\\", "pro");
        is("~", "C:\\Users\\", "me");
        is("~\\", "C:\\Users\\me\\", "");
        is("~/Down", "C:\\Users\\me\\", "Down");
        is("%APPDATA%\\", "C:\\Users\\me\\AppData\\Roaming\\", "");
        is("\\\\nas\\films\\", "\\\\nas\\films\\", "");
        is("\\\\nas\\films\\a b", "\\\\nas\\films\\", "a b");
        is("\"C:\\a b\\", "C:\\a b\\", "");
        for words in ["", "budget", "c", "c:x", "note: call", "~tilde", "50% off", "%NOPE%\\", "\\\\nas", "\\\\nas\\films", "\\", "timer 10"] {
            assert_eq!(at(words), None, "{words}");
        }
    }

    #[test]
    fn a_name_back() {
        assert_eq!(back("C:\\Users\\me").as_deref(), Some("C:\\Users\\"));
        assert_eq!(back("C:\\Users\\").as_deref(), Some("C:\\"));
        assert_eq!(back("C:\\").as_deref(), Some(""));
        assert_eq!(back("two words"), None);
    }
}
