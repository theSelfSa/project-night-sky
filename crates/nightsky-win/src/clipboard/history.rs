//! Windows' clipboard history, for Start's Inbox. Read only when asked: nothing
//! here runs unless its caller has the switch on. What was copied is never
//! logged; only how the read went ([`Status`]).

use std::time::{Duration, Instant};

use windows::core::Interface;
use windows_future::{AsyncStatus, IAsyncOperation};

/// How a read of the history went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Success,
    /// Windows wouldn't let it be read (Project Night Sky wasn't in front, say).
    AccessDenied,
    /// Clipboard history is off in Windows' settings.
    Disabled,
    /// Anything else: the history didn't answer.
    Failed,
}

impl Status {
    /// Windows' `ClipboardHistoryItemsResultStatus`.
    pub fn of(code: i32) -> Status {
        match code {
            0 => Status::Success,
            1 => Status::AccessDenied,
            2 => Status::Disabled,
            _ => Status::Failed,
        }
    }

    /// As the log says it.
    pub fn name(self) -> &'static str {
        match self {
            Status::Success => "Success",
            Status::AccessDenied => "AccessDenied",
            Status::Disabled => "ClipboardHistoryDisabled",
            Status::Failed => "Failed",
        }
    }
}

/// A text in the history: its id (to put it back) and its words, cut to
/// as much as anyone will see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub text: String,
}

/// What a history entry says of itself before its words are read: the
/// formats it holds, whether it says a history may keep it (none when it says
/// nothing that can be read), and the app it came from, where Windows knows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub formats: Vec<String>,
    pub may_be_kept: Option<bool>,
    pub app: String,
    pub package: String,
}

/// Password managers, as their names or packages read, in lower case with
/// no spaces: nothing they copied is shown, whatever formats it holds.
pub const PASSWORD_MANAGERS: [&str; 11] = ["1password", "bitwarden", "keepass", "lastpass", "dashlane", "keeper", "nordpass", "protonpass", "enpass", "roboform", "passwordmanager"];

/// The text format's name in the history.
const TEXT: &str = "Text";

/// As much of a copied text as is kept.
pub const MOST_CHARACTERS: usize = 400;

/// Whether `e` may be shown: it holds text, the program that copied it doesn't
/// want it left alone, and it isn't from a password manager.
pub fn shown(e: &Entry) -> bool {
    let has = |name: &str| e.formats.iter().any(|f| f.eq_ignore_ascii_case(name));
    let squashed = |s: &str| s.chars().filter(|c| !c.is_whitespace() && *c != '-' && *c != '_').collect::<String>().to_lowercase();
    let (app, package) = (squashed(&e.app), squashed(&e.package));
    has(TEXT) && !super::left_alone(has, || e.may_be_kept) && !PASSWORD_MANAGERS.iter().any(|p| app.contains(p) || package.contains(p))
}

/// A copied text as it's kept: None when it's only spaces; else cut to
/// [`MOST_CHARACTERS`].
pub fn kept(text: &str) -> Option<String> {
    (!text.trim().is_empty()).then(|| text.chars().take(MOST_CHARACTERS).collect())
}

/// COM as Windows' clipboard class needs it, for this thread: it refuses a
/// multithreaded one, and every read would fail.
fn com() {
    // SAFETY: this thread's own; already set up, it stays as it is.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
}

/// What `op` comes to, or nothing if it fails or takes three seconds. This
/// thread's messages go on meanwhile: a clipboard answer can come as one, and
/// waiting without them would wait for ever.
fn waited<T: windows::core::RuntimeType + 'static>(op: &IAsyncOperation<T>) -> Option<T> {
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT};
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        match op.Status().ok()? {
            AsyncStatus::Completed => return op.GetResults().ok(),
            AsyncStatus::Started if Instant::now() < until => {}
            _ => return None,
        }
        // SAFETY: waits for this thread's messages or 5 ms, and gives them out.
        unsafe {
            MsgWaitForMultipleObjects(None, false, 5, QS_ALLINPUT);
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
    }
}

/// What `content` says about being kept in a history: Windows hands the
/// format's number over as a stream.
fn may_be_kept(content: &windows::ApplicationModel::DataTransfer::DataPackageView) -> Option<bool> {
    use windows::Storage::Streams::{DataReader, IRandomAccessStream};
    let name = windows::core::HSTRING::from(super::MAY_BE_KEPT);
    if !content.Contains(&name).unwrap_or(false) {
        return None;
    }
    let stream: IRandomAccessStream = waited(&content.GetDataAsync(&name).ok()?)?.cast().ok()?;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).ok()?).ok()?;
    let mut bytes = [0u8; 4];
    (waited(&reader.LoadAsync(4).ok()?.cast::<IAsyncOperation<u32>>().ok()?)? == 4).then_some(())?;
    reader.ReadBytes(&mut bytes).ok()?;
    Some(super::says_yes(&bytes))
}

/// The newest `most` texts in the history that may be shown, newest first,
/// and how the read went. Waits on Windows, so on a thread of its own.
pub fn read(most: usize) -> (Status, Vec<Item>) {
    use windows::ApplicationModel::DataTransfer::Clipboard;
    com();
    let Some(result) = Clipboard::GetHistoryItemsAsync().ok().and_then(|op| waited(&op)) else { return (Status::Failed, Vec::new()) };
    let status = result.Status().map_or(Status::Failed, |s| Status::of(s.0));
    if status != Status::Success {
        return (status, Vec::new());
    }
    let Ok(items) = result.Items() else { return (Status::Failed, Vec::new()) };
    let mut out = Vec::new();
    for at in 0..items.Size().unwrap_or(0) {
        if out.len() >= most {
            break;
        }
        let Ok(item) = items.GetAt(at) else { continue };
        let Ok(content) = item.Content() else { continue };
        let formats = content.AvailableFormats().map(|v| (0..v.Size().unwrap_or(0)).filter_map(|k| v.GetAt(k).ok()).map(|h| h.to_string()).collect()).unwrap_or_default();
        let props = content.Properties().ok();
        let app = props.as_ref().and_then(|p| p.ApplicationName().ok()).map(|h| h.to_string()).unwrap_or_default();
        let package = props.as_ref().and_then(|p| p.PackageFamilyName().ok()).map(|h| h.to_string()).unwrap_or_default();
        let may_be_kept = may_be_kept(&content);
        if !shown(&Entry { formats, may_be_kept, app, package }) {
            continue;
        }
        let Some(text) = content.GetTextAsync().ok().and_then(|op| waited(&op)) else { continue };
        let (Some(text), Ok(id)) = (kept(&text.to_string()), item.Id()) else { continue };
        out.push(Item { id: id.to_string(), text });
    }
    (status, out)
}

/// Puts the history's item `id` back on the clipboard, as the history's own
/// panel does; false when it's gone or Windows says no. On a thread of its
/// own, as [`read`].
pub fn copy_back(id: &str) -> bool {
    use windows::ApplicationModel::DataTransfer::{Clipboard, SetHistoryItemAsContentStatus};
    com();
    let Some(result) = Clipboard::GetHistoryItemsAsync().ok().and_then(|op| waited(&op)) else { return false };
    let Ok(items) = result.Items() else { return false };
    (0..items.Size().unwrap_or(0))
        .filter_map(|k| items.GetAt(k).ok())
        .find(|item| item.Id().is_ok_and(|i| i == id))
        .is_some_and(|item| Clipboard::SetHistoryItemAsContent(&item).is_ok_and(|s| s == SetHistoryItemAsContentStatus::Success))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up entry holding `formats`, from `app`.
    fn entry(formats: &[&str], app: &str) -> Entry {
        Entry { formats: formats.iter().map(|f| f.to_string()).collect(), may_be_kept: None, app: app.into(), package: String::new() }
    }

    #[test]
    fn the_status_is_windows_and_anything_else_failed() {
        assert_eq!([0, 1, 2, 3, -1].map(Status::of), [Status::Success, Status::AccessDenied, Status::Disabled, Status::Failed, Status::Failed]);
        assert_eq!(Status::of(2).name(), "ClipboardHistoryDisabled");
    }

    #[test]
    fn a_text_is_shown_unless_a_private_format_or_a_password_manager_says_not() {
        assert!(shown(&entry(&["Text", "Rich Text Format"], "Sample Notes")));
        assert!(!shown(&entry(&["Bitmap"], "Sample Paint")), "only texts");
        for private in [super::super::LEFT_ALONE[0], super::super::LEFT_ALONE[1], super::super::MAY_BE_KEPT] {
            assert!(!shown(&entry(&["Text", private], "Sample Notes")), "{private}");
            assert!(!shown(&entry(&["Text", &private.to_lowercase()], "")), "{private}, any case");
        }
        for app in ["1Password", "Bitwarden", "KeePassXC", "LastPass", "Proton Pass", "Keeper Password Manager"] {
            assert!(!shown(&entry(&["Text"], app)), "{app}");
        }
        let packaged = Entry { formats: vec!["Text".into()], may_be_kept: None, app: String::new(), package: "Sample.Bitwarden_0000000000000".into() };
        assert!(!shown(&packaged), "by its package too");
    }

    #[test]
    fn a_text_its_maker_says_may_be_kept_is_shown_and_one_that_says_not_isnt() {
        let says = |may_be_kept, formats: &[&str]| shown(&Entry { may_be_kept, ..entry(formats, "Sample Notes") });
        let may = super::super::MAY_BE_KEPT;
        assert!(says(Some(true), &["Text", may]), "it says yes");
        assert!(!says(Some(false), &["Text", may]), "it says no");
        assert!(!says(None, &["Text", may]), "nothing that can be read counts as no");
        assert!(!says(Some(true), &["Text", may, "Clipboard Viewer Ignore"]), "another format still says no");
    }

    /// The number read as Windows hands it to a history reader, from a
    /// clipboard of the test's own.
    #[test]
    fn what_a_copy_says_about_being_kept_is_read_from_windows() {
        use super::super::{CF_UNICODETEXT, MAY_BE_KEPT, apart, format, set_formats, wide};
        use windows::ApplicationModel::DataTransfer::Clipboard;
        use windows::core::{HSTRING, PCWSTR};
        apart::run("clipboard::history::tests::what_a_copy_says_about_being_kept_is_read_from_windows", || {
            com();
            assert!(Clipboard::IsHistoryEnabled().is_ok(), "Windows' clipboard answers a thread set up as the reader's");
            let name = HSTRING::from(MAY_BE_KEPT);
            let id = format(PCWSTR(name.as_ptr()));
            for (block, says) in [(Some(vec![1, 0, 0, 0]), Some(true)), (Some(vec![0; 4]), Some(false)), (Some(vec![1]), None), (None, None)] {
                let mut formats = vec![(CF_UNICODETEXT, wide("made-up words"))];
                formats.extend(block.clone().map(|b| (id, b)));
                assert!(set_formats(&formats));
                assert_eq!(may_be_kept(&Clipboard::GetContent().unwrap()), says, "{block:?}");
            }
        });
    }

    #[test]
    fn only_spaces_is_nothing_and_a_long_text_is_cut() {
        assert_eq!(kept("  \n\t"), None);
        assert_eq!(kept("made-up words").as_deref(), Some("made-up words"));
        assert_eq!(kept(&"é".repeat(MOST_CHARACTERS + 50)).map(|t| t.chars().count()), Some(MOST_CHARACTERS));
    }
}
