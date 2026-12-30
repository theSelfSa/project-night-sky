//! Asking Everything, when it runs: it has every name already, so Project Night Sky
//! makes no index of its own. This is its documented window messages
//! (voidtools' IPC, "query 2"): a `WM_COPYDATA` with what to look for, and
//! one back with what it found. None of its files are used.

use std::cell::RefCell;
use std::time::Duration;

use nightsky_search::names::{Found, Place, rate};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, HWND_MESSAGE, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT, RegisterClassW, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_COPYDATA, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

use crate::rules::Rules;

/// Everything's hidden window, there as long as it runs.
const THEIRS: PCWSTR = w!("EVERYTHING_TASKBAR_NOTIFICATION");
/// `EVERYTHING_IPC_COPYDATA_QUERY2W`.
const QUERY2: usize = 18;
/// Wanted of each: its name and its folder's path.
const NAME_AND_PATH: u32 = 0x1 | 0x2;
/// `EVERYTHING_IPC_SORT_DATE_MODIFIED_DESCENDING`: it has no order by how
/// well a name matches, so the latest are taken and put in order here.
const LATEST_FIRST: u32 = 14;
/// `EVERYTHING_IPC_FOLDER`.
const IS_FOLDER: u32 = 1;
/// Taken to choose from.
const MOST: u32 = 400;
/// Longer than this and it isn't waited for.
const WAIT: Duration = Duration::from_millis(400);

pub fn running() -> bool {
    window().is_some()
}

fn window() -> Option<HWND> {
    // SAFETY: looks a window up by its class.
    unsafe { FindWindowW(THEIRS, None) }.ok().filter(|h| !h.is_invalid())
}

/// What the search words are to Everything: each in quotes, so none is taken
/// for one of its operators. What's always left out here is left out there too:
/// the newest of a common word are mostly programs' own files.
fn asked(text: &str, windows: &str) -> String {
    let mut words = text.split_whitespace().map(|w| w.replace('"', "")).filter(|w| !w.is_empty()).map(|w| format!("\"{w}\"")).collect::<Vec<_>>();
    if !words.is_empty() {
        let inside = ["\\AppData\\", "\\node_modules\\", "\\$Recycle.Bin\\"].map(str::to_string).into_iter().chain((windows.len() > 3).then(|| format!("{}\\", windows.trim_end_matches('\\'))));
        words.extend(inside.map(|p| format!("!\"{p}\"")));
    }
    words.join(" ")
}

fn query(reply_to: HWND, id: u32, text: &str) -> Vec<u8> {
    let head = [reply_to.0 as usize as u32, id, 0, 0, MOST, NAME_AND_PATH, LATEST_FIRST];
    let mut out: Vec<u8> = head.iter().flat_map(|n| n.to_le_bytes()).collect();
    out.extend(asked(text, &std::env::var("SystemRoot").unwrap_or_default()).encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    out
}

/// Reads an answer: (name, its folder, whether it's a folder itself).
fn answer(b: &[u8]) -> Vec<(String, String, bool)> {
    let n = |at: usize| b.get(at..at + 4).and_then(|x| x.try_into().ok()).map(u32::from_le_bytes);
    // Words with their length in letters in front, and a nought after.
    let words = |at: usize| {
        let len = n(at)? as usize;
        let units: Vec<u16> = b.get(at + 4..at + 4 + len.checked_mul(2)?)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some((String::from_utf16_lossy(&units), at + 4 + len * 2 + 2))
    };
    let (Some(count), Some(has)) = (n(4), n(12)) else { return Vec::new() };
    if has != NAME_AND_PATH {
        return Vec::new();
    }
    (0..count.min(MOST) as usize)
        .filter_map(|i| {
            let flags = n(20 + i * 8)?;
            let (name, next) = words(n(24 + i * 8)? as usize)?;
            let (path, _) = words(next)?;
            Some((name, path, flags & IS_FOLDER != 0))
        })
        .collect()
}

thread_local! {
    /// The answer waited for: its id, and what came.
    static CAME: RefCell<(u32, Option<Vec<u8>>)> = const { RefCell::new((0, None)) };
}

unsafe extern "system" fn hear(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_COPYDATA && lparam.0 != 0 {
        // SAFETY: for WM_COPYDATA, `lparam` points at this, good for the call.
        let data = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
        CAME.with(|c| {
            let mut c = c.borrow_mut();
            if data.dwData == c.0 as usize && !data.lpData.is_null() {
                // SAFETY: `cbData` bytes at `lpData`, copied before returning.
                c.1 = Some(unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize) }.to_vec());
            }
        });
        return LRESULT(1);
    }
    // SAFETY: passes the message on unchanged.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// The way to Everything: a window its answers come to. Stays on its thread.
pub struct Everything {
    ours: HWND,
    id: u32,
}

impl Everything {
    pub fn new() -> Option<Everything> {
        // SAFETY: a message-only window of our own on this thread.
        unsafe {
            let module = GetModuleHandleW(None).ok()?;
            let class = WNDCLASSW { lpfnWndProc: Some(hear), hInstance: module.into(), lpszClassName: w!("NightSky-index"), ..Default::default() };
            RegisterClassW(&class);
            let ours = CreateWindowExW(WINDOW_EX_STYLE(0), w!("NightSky-index"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(module.into()), None).ok()?;
            // Its own answer may come from a program with more rights.
            let _ = windows::Win32::UI::WindowsAndMessaging::ChangeWindowMessageFilterEx(ours, WM_COPYDATA, windows::Win32::UI::WindowsAndMessaging::MSGFLT_ALLOW, None);
            Some(Everything { ours, id: 0 })
        }
    }

    /// The best `most` for `text`; none when it isn't running, didn't
    /// answer, or runs with more rights than Project Night Sky.
    pub fn find(&mut self, text: &str, most: usize, rules: &Rules) -> Option<Vec<Found>> {
        self.find_from(window()?, text, most, rules)
    }

    fn find_from(&mut self, theirs: HWND, text: &str, most: usize, rules: &Rules) -> Option<Vec<Found>> {
        self.id = self.id.wrapping_add(1).max(1);
        CAME.with(|c| *c.borrow_mut() = (self.id, None));
        let asked = query(self.ours, self.id, text);
        let data = COPYDATASTRUCT { dwData: QUERY2, cbData: asked.len() as u32, lpData: asked.as_ptr() as *mut _ };
        let mut took = 0usize;
        let until = std::time::Instant::now() + WAIT;
        // SAFETY: `data` and what it points at outlive the call, which ends
        // in time even when the other side hangs.
        unsafe { SendMessageTimeoutW(theirs, WM_COPYDATA, WPARAM(self.ours.0 as usize), LPARAM((&data as *const COPYDATASTRUCT) as isize), SMTO_ABORTIFHUNG, WAIT.as_millis() as u32, Some(&mut took)) };
        if took == 0 {
            return None;
        }
        let came = loop {
            if let Some(came) = CAME.with(|c| c.borrow_mut().1.take()) {
                break came;
            }
            let left = until.checked_duration_since(std::time::Instant::now())?;
            // SAFETY: this thread's own messages; a sent one is heard inside
            // PeekMessage.
            unsafe {
                MsgWaitForMultipleObjectsEx(None, left.as_millis() as u32 + 1, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
            }
        };
        let mut found: Vec<Found> = answer(&came)
            .into_iter()
            .filter_map(|(name, folder, is_folder)| {
                let path = if folder.is_empty() || folder.ends_with('\\') { format!("{folder}{name}") } else { format!("{folder}\\{name}") };
                // As the index leaves things out, by what the path shows.
                let left_out = rules.inside_off(&path) || folder.split('\\').any(|p| rules.leaves_out(p, crate::rules::FOLDER, 0) || p.eq_ignore_ascii_case("AppData"));
                let place = path.match_indices('\\').filter_map(|(i, _)| rules.place(&path[..i])).next_back().unwrap_or(Place::Other);
                (!left_out).then(|| rate(text, &name, is_folder, place).map(|score| Found { path, name, folder: is_folder, score }))?
            })
            .collect();
        found.sort_by_key(|f| std::cmp::Reverse(f.score));
        found.truncate(most);
        Some(found)
    }
}

impl Drop for Everything {
    fn drop(&mut self) {
        // SAFETY: our own window, on its own thread.
        let _ = unsafe { DestroyWindow(self.ours) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_as_it_is_written() {
        let q = query(HWND(0x1234 as *mut _), 7, "my \"file");
        let n: Vec<u32> = q[..28].chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
        assert_eq!(n, [0x1234, 7, 0, 0, 400, 3, 14]);
        let text: Vec<u16> = q[28..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        assert!(String::from_utf16(&text).unwrap().starts_with("\"my\" \"file\" !\"\\AppData\\\" "));
        assert_eq!(asked("log", "C:\\Windows"), r#""log" !"\AppData\" !"\node_modules\" !"\$Recycle.Bin\" !"C:\Windows\""#);
        assert_eq!(asked(" \" ", "C:\\Windows"), "", "nothing asked, nothing left out");
    }

    /// An answer as Everything lays it out.
    fn made(items: &[(&str, &str, bool)]) -> Vec<u8> {
        let mut b: Vec<u8> = [items.len() as u32, items.len() as u32, 0, NAME_AND_PATH, LATEST_FIRST].iter().flat_map(|n| n.to_le_bytes()).collect();
        let mut data = Vec::new();
        for (name, path, folder) in items {
            b.extend(u32::from(*folder).to_le_bytes());
            b.extend((20 + items.len() as u32 * 8 + data.len() as u32).to_le_bytes());
            for t in [name, path] {
                data.extend((t.encode_utf16().count() as u32).to_le_bytes());
                data.extend(t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
            }
        }
        b.extend(data);
        b
    }

    #[test]
    fn an_answer_is_read() {
        let b = made(&[("Plan.md", "E:\\Work", false), ("Plans", "E:\\", true)]);
        assert_eq!(answer(&b), [("Plan.md".into(), "E:\\Work".into(), false), ("Plans".into(), "E:\\".into(), true)]);
        for cut in 0..b.len() {
            let _ = answer(&b[..cut]);
        }
        assert!(answer(&[0xFF; 64]).is_empty());
    }

    unsafe extern "system" fn stand_in(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if message == WM_COPYDATA {
            let data = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
            let q = unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize) };
            let n = |i: usize| u32::from_le_bytes(q[i * 4..i * 4 + 4].try_into().unwrap());
            assert_eq!(data.dwData, QUERY2);
            let mut b = made(&[("old plans.txt", "E:\\Work", false), ("plan.md", "C:\\Users\\me\\Notes", false), ("plan.md", "C:\\Windows\\x", false), ("plan.md", "E:\\a\\node_modules\\b", false), ("Plan", "E:\\", true)]);
            let back = COPYDATASTRUCT { dwData: n(1) as usize, cbData: b.len() as u32, lpData: b.as_mut_ptr().cast() };
            unsafe { windows::Win32::UI::WindowsAndMessaging::SendMessageW(HWND(n(0) as usize as *mut _), WM_COPYDATA, Some(WPARAM(hwnd.0 as usize)), Some(LPARAM((&back as *const COPYDATASTRUCT) as isize))) };
            return LRESULT(1);
        }
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    /// The whole way there and back, with a window of our own that answers
    /// as Everything does.
    #[test]
    fn asks_and_is_answered() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            let module = GetModuleHandleW(None).unwrap();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(stand_in), hInstance: module.into(), lpszClassName: w!("NightSky-index-stand-in"), ..Default::default() });
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("NightSky-index-stand-in"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(module.into()), None).unwrap();
            tx.send(h.0 as isize).unwrap();
            let mut m = MSG::default();
            while windows::Win32::UI::WindowsAndMessaging::GetMessageW(&mut m, None, 0, 0).as_bool() {
                DispatchMessageW(&m);
            }
        });
        let theirs = HWND(rx.recv().unwrap() as *mut _);
        let rules = Rules::new(&[], "C:\\Windows", "C:\\Users\\me", &[]);
        let mut e = Everything::new().unwrap();
        let found = e.find_from(theirs, "plan", 10, &rules).expect("answered");
        let paths: Vec<&str> = found.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["C:\\Users\\me\\Notes\\plan.md", "E:\\Plan", "E:\\Work\\old plans.txt"]);
        // A window that doesn't know the question isn't waited for.
        assert!(e.find_from(e.ours, "plan", 10, &rules).is_none_or(|f| f.is_empty()));
    }
}
