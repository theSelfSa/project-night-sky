//! The words chosen in the app in front, read the way a screen reader reads
//! them (UI Automation's text), never through the clipboard: what's selected,
//! or with nothing selected, the word the caret is in.

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomationTextPattern, TextUnit_Word, UIA_TextPatternId};

/// The most characters taken: a look-up is for a word or a phrase.
pub const MOST: usize = 120;

/// The words selected in the focused field of the app in front, or the word
/// the caret is in; none when that field doesn't tell its text.
pub fn chosen_words() -> Option<String> {
    // SAFETY: COM on this thread (the caller's own, never a window's); every
    // object is released as it goes out of scope.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let focused = automation.GetFocusedElement().ok()?;
        let text: IUIAutomationTextPattern = focused.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
        let ranges = text.GetSelection().ok()?;
        if ranges.Length().ok()? < 1 {
            return None;
        }
        let range = ranges.GetElement(0).ok()?;
        let chosen = range.GetText(MOST as i32 * 4).map(|t| t.to_string()).unwrap_or_default();
        if let Some(words) = tidy(&chosen) {
            return Some(words);
        }
        // Nothing selected: the word the caret is in, as just typed.
        range.ExpandToEnclosingUnit(TextUnit_Word).ok()?;
        tidy(&range.GetText(MOST as i32 * 4).ok()?.to_string())
    }
}

/// Words fit to look up: one line, spaces single, trimmed of what a word
/// carries round it, cut short at a word; none when nothing's left.
pub fn tidy(text: &str) -> Option<String> {
    let one: Vec<&str> = text.split_whitespace().collect();
    let mut words = one.join(" ");
    let edge = |c: char| !c.is_alphanumeric() && !matches!(c, '+' | '#' | '\'' | '-');
    words = words.trim_matches(edge).to_string();
    if words.chars().count() > MOST {
        let cut: String = words.chars().take(MOST).collect();
        words = match cut.rfind(' ') {
            Some(at) if at > 0 => cut[..at].to_string(),
            _ => cut,
        };
    }
    (!words.is_empty()).then_some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_tidied_for_a_look_up() {
        assert_eq!(tidy("  serendipity, ").as_deref(), Some("serendipity"));
        assert_eq!(tidy("\"made-up\nphrase\"").as_deref(), Some("made-up phrase"));
        assert_eq!(tidy("C++").as_deref(), Some("C++"));
        assert_eq!(tidy(" .,; "), None);
        assert_eq!(tidy(""), None);
        let long = "word ".repeat(60);
        let cut = tidy(&long).unwrap();
        assert!(cut.chars().count() <= MOST && cut.ends_with("word"));
    }
}
