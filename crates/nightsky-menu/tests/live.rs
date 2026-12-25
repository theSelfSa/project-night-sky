//! The helper itself, on files the test makes: in a scratch folder, in an
//! Explorer window of the test's own. Run by hand, with nobody at the PC:
//!
//! `cargo test -p nightsky-menu --test live -- --ignored --nocapture`
//!
//! Nothing here copies, cuts, pastes or shares: the clipboard isn't touched.
//! What's printed is numbers and Windows' own names for verbs.

// `explorer.exe` hands the folder over to Explorer and ends.
#![allow(clippy::type_complexity, clippy::zombie_processes)]

use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use nightsky_ipc::menu::{Ask, Column, Kind, Line, Out, Place, Say, Verb, View};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

struct Helper {
    child: Child,
    said: Receiver<Say>,
    id: u32,
}

impl Helper {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_nightsky-menu")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let mut from = BufReader::new(child.stdout.take().unwrap());
        let (tx, said) = channel();
        std::thread::spawn(move || {
            while let Ok(say) = Say::read(&mut from) {
                if tx.send(say).is_err() {
                    break;
                }
            }
        });
        Self { child, said, id: 0 }
    }

    fn ask(&mut self, ask: Ask) {
        ask.write(self.child.stdin.as_mut().unwrap()).unwrap();
    }

    fn hear<T>(&self, ms: u64, mut want: impl FnMut(Say) -> Option<T>) -> T {
        let until = Instant::now() + Duration::from_millis(ms);
        loop {
            let say = self.said.recv_timeout(until.saturating_duration_since(Instant::now())).expect("an answer in time");
            if let Some(t) = want(say) {
                return t;
            }
        }
    }

    fn look(&mut self, top: HWND, at: Option<(i32, i32)>) -> Option<Place> {
        self.id += 1;
        let (id, began) = (self.id, Instant::now());
        self.ask(Ask::Look { id, top: top.0 as isize, at });
        let place = self.hear(5000, |s| if let Say::Looked { id: i, place } = s { (i == id).then_some(place) } else { None });
        println!("look: {:.1} ms, {place:?}", began.elapsed().as_secs_f64() * 1000.0);
        place
    }

    /// The whole menu: its lines, what's behind them, and how many pictures.
    fn menu(&mut self) -> (Vec<Line>, Vec<(u32, Vec<Line>)>, usize) {
        let (id, began) = (self.id, Instant::now());
        self.ask(Ask::Menu { id });
        let lines = self.hear(8000, |s| if let Say::Lines { behind: 0, lines, .. } = s { Some(lines) } else { None });
        let first = began.elapsed();
        let mut behind = Vec::new();
        self.hear(8000, |s| match s {
            Say::Lines { behind: b, lines, .. } => {
                behind.push((b, lines));
                None
            }
            Say::Full { .. } => Some(()),
            _ => None,
        });
        let full = began.elapsed();
        let mut pictures = 0;
        while let Ok(Say::Icon { .. }) = self.said.recv_timeout(Duration::from_millis(300)) {
            pictures += 1;
        }
        println!("menu: {} lines after {:.1} ms, {} behind them after {:.1} ms, {pictures} pictures", lines.len(), first.as_secs_f64() * 1000.0, behind.iter().map(|b| b.1.len()).sum::<usize>(), full.as_secs_f64() * 1000.0);
        (lines, behind, pictures)
    }

    fn act(&mut self, verb: Verb) -> Out {
        let id = self.id;
        self.ask(Ask::Do { id, verb });
        self.ran()
    }

    fn ran(&self) -> Out {
        self.hear(15_000, |s| if let Say::Ran { out, .. } = s { Some(out) } else { None })
    }
}

fn wait<T>(what: &str, ms: u64, mut f: impl FnMut() -> Option<T>) -> T {
    let until = Instant::now() + Duration::from_millis(ms);
    loop {
        if let Some(t) = f() {
            return t;
        }
        assert!(Instant::now() < until, "waited for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Every Explorer window there is.
fn explorers() -> Vec<isize> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let mut name = [0u16; 32];
        // SAFETY: `l` is the list below, for the length of the call.
        unsafe {
            let n = GetClassNameW(h, &mut name) as usize;
            if String::from_utf16_lossy(&name[..n]) == "CabinetWClass" {
                (*(l.0 as *mut Vec<isize>)).push(h.0 as isize);
            }
        }
        true.into()
    }
    let mut all = Vec::new();
    // SAFETY: the callback only runs during the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize)) };
    all
}

/// The test's own Explorer window, closed with it.
struct Window(HWND, PathBuf);

impl Window {
    fn open(folder: &Path) -> Self {
        let before = explorers();
        Command::new("explorer.exe").arg("/n,").arg(folder).spawn().unwrap();
        // The new one, and only if it's called what the scratch folder is.
        let name = folder.file_name().unwrap().to_string_lossy().to_string();
        let h = wait("the Explorer window", 15_000, || {
            explorers().into_iter().filter(|h| !before.contains(h)).find(|h| {
                let mut t = [0u16; 256];
                // SAFETY: fills a local buffer.
                let n = unsafe { GetWindowTextW(HWND(*h as *mut _), &mut t) } as usize;
                String::from_utf16_lossy(&t[..n]).starts_with(&name)
            })
        });
        std::thread::sleep(Duration::from_millis(1500));
        Self(HWND(h as *mut _), folder.to_path_buf())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: asks the test's own window to close.
        let _ = unsafe { PostMessageW(Some(self.0), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        // Explorer holds on to the folder for a moment.
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.1).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn reader() -> IUIAutomation {
    // SAFETY: an ordinary COM object.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap()
    }
}

/// Where an item is on screen, by its name, in a window.
fn item_at(window: HWND, name: &str) -> (i32, i32) {
    let uia = reader();
    wait("an item", 5000, || {
        // SAFETY: reads the test's own window.
        unsafe {
            let root = uia.ElementFromHandle(window).ok()?;
            let named = uia.CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(name)).ok()?;
            let item = uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ListItemControlTypeId.0)).ok()?;
            let e = root.FindFirst(TreeScope_Descendants, &uia.CreateAndCondition(&named, &item).ok()?).ok()?;
            let r: RECT = e.CurrentBoundingRectangle().ok()?;
            Some((r.left + 20, (r.top + r.bottom) / 2))
        }
    })
}

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nightsky-menu-test-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("folder")).unwrap();
    for f in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(dir.join(f), "made by a test").unwrap();
    }
    dir
}

#[test]
#[ignore = "opens an Explorer window of its own on a scratch folder"]
fn a_look_a_menu_and_the_verbs_on_files_of_its_own() {
    // SAFETY: before any window is looked at.
    let _ = unsafe { windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let dir = scratch();
    let path = |n: &str| dir.join(n).display().to_string();
    let mut helper = Helper::start();
    let began = Instant::now();
    helper.ask(Ask::Warm);
    helper.hear(20_000, |s| matches!(s, Say::Ready).then_some(()));
    println!("warm after {:.0} ms", began.elapsed().as_secs_f64() * 1000.0);

    let window = Window::open(&dir);
    let top = window.0;
    wait("the test's window in front", 5000, || {
        // Windows lets the program that had the last input bring a window
        // forward: a move of nothing counts as that.
        let nothing = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: MOUSEEVENTF_MOVE, ..Default::default() } } };
        // SAFETY: an input of the right size.
        unsafe { SendInput(&[nothing], size_of::<INPUT>() as i32) };
        nightsky_win::focus::bring_forward_now(top.0 as isize);
        (nightsky_win::window::front() == Some(top.0 as isize)).then_some(())
    });

    // A file, its menu, and the same again warm.
    let at = item_at(top, "a.txt");
    // SAFETY: the test only points at its own window.
    assert_eq!(unsafe { GetAncestor(WindowFromPoint(POINT { x: at.0, y: at.1 }), GA_ROOT) }, top, "nothing is over the test's window");
    let place = helper.look(top, Some(at)).expect("a file");
    assert_eq!((place.kind, place.count, place.path.as_str()), (Kind::Files, 1, path("a.txt").as_str()));
    assert!(place.can.copy && place.can.cut && place.can.delete && place.can.rename && !place.desktop);
    let (lines, behind, pictures) = helper.menu();
    let verbs: Vec<&str> = lines.iter().map(|l| l.verb.as_str()).filter(|v| !v.is_empty()).collect();
    println!("verbs: {verbs:?}");
    assert!(["delete", "rename", "properties", "copy", "cut"].iter().all(|v| verbs.contains(v)));
    assert!(!verbs.contains(&"copyaspath") && !verbs.contains(&"windows.share"));
    assert!(pictures > 0 && behind.iter().any(|(_, l)| l.len() > 1), "lines behind lines, and pictures");
    for _ in 0..5 {
        helper.look(top, Some(at));
        helper.menu();
    }

    // A folder, and the empty space beside them.
    let place = helper.look(top, Some(item_at(top, "folder"))).expect("a folder");
    assert_eq!((place.kind, place.path.as_str()), (Kind::Folder, path("folder").as_str()));
    let mut r = RECT::default();
    // SAFETY: fills a local rectangle.
    unsafe { GetWindowRect(top, &mut r).unwrap() };
    let empty = (r.right - 80, r.bottom - 90);
    let place = helper.look(top, Some(empty)).expect("the background");
    assert_eq!((place.kind, place.path.as_str(), place.count), (Kind::Background, dir.display().to_string().as_str(), 0));
    let (_, behind, _) = helper.menu();
    let new = behind.iter().find(|(_, l)| l.iter().any(|l| l.verb == "newfolder")).expect("New is there").1.clone();

    // How it's shown and sorted.
    for v in [View::Tiles, View::Details] {
        assert_eq!(helper.act(Verb::View(v)), Out::Done);
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(helper.look(top, Some(empty)).unwrap().view, Some(v));
    }
    assert_eq!(helper.act(Verb::Sort(Column::Date, true)), Out::Done);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(helper.look(top, Some(empty)).unwrap().sort, Some((Column::Date, true)));
    assert_eq!(helper.act(Verb::Sort(Column::Name, false)), Out::Done);

    // A new folder, whose name is then up to be typed.
    helper.menu();
    let id = helper.id;
    let line = new.iter().find(|l| l.verb == "newfolder").unwrap().id;
    let count = || std::fs::read_dir(&dir).unwrap().count();
    let before = count();
    helper.ask(Ask::Run { id, line });
    assert_eq!(helper.ran(), Out::Done);
    wait("the new folder", 3000, || (count() == before + 1).then_some(()));
    // The box a name is typed in has the keyboard, within Explorer's window.
    let focus = || {
        let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        // SAFETY: a plain query about the test's own window's thread.
        unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(top, None), &mut g) }.ok()?;
        Some(nightsky_win::focus::class(g.hwndFocus.0 as isize))
    };
    let renaming = || (focus()? == "Edit").then_some(());
    wait("the new folder's name to type", 3000, renaming);
    println!("new: its name is up to be typed");

    // The selection, with no point: what `menu:context` does.
    let at = item_at(top, "b.txt");
    helper.look(top, Some(at)).unwrap();
    let place = helper.look(top, None).expect("what's selected");
    assert_eq!(place.path, path("b.txt"));
    let id = helper.id;
    helper.ask(Ask::Paths { id });
    assert_eq!(helper.hear(3000, |s| if let Say::Paths { paths, .. } = s { Some(paths) } else { None }), [path("b.txt")]);
    assert_eq!(helper.act(Verb::Rename), Out::Done);
    wait("the name to type", 2000, renaming);
    println!("rename: its name is up to be typed, and the new folder's isn't");
    // And with no other being typed.
    helper.look(top, Some(item_at(top, "c.txt"))).unwrap();
    assert_eq!(helper.act(Verb::Refresh), Out::Done);
    wait("no name to type", 2000, || renaming().is_none().then_some(()));
    helper.look(top, Some(item_at(top, "c.txt"))).unwrap();
    assert_eq!(helper.act(Verb::Rename), Out::Done);
    wait("the name to type", 2000, renaming);

    // Deleting, into the Recycle Bin, and what's gone is said to be.
    helper.look(top, Some(item_at(top, "a.txt"))).unwrap();
    assert_eq!(helper.act(Verb::Delete), Out::Done);
    assert!(!dir.join("a.txt").exists());
    assert_eq!(helper.act(Verb::Delete), Out::Gone);
    // The menu's own Delete line goes the same way.
    helper.look(top, Some(item_at(top, "c.txt"))).unwrap();
    let (lines, ..) = helper.menu();
    let (id, line) = (helper.id, lines.iter().find(|l| l.verb == "delete").unwrap().id);
    helper.ask(Ask::Run { id, line });
    assert_eq!(helper.ran(), Out::Done);
    assert!(!dir.join("c.txt").exists());

    // Told there's nothing more, it leaves.
    drop(window);
    drop(helper.child.stdin.take());
    let left = Instant::now();
    wait("the helper to leave", 10_000, || helper.child.try_wait().unwrap().map(|s| assert!(s.success())));
    println!("it left after {:.1} s", left.elapsed().as_secs_f64());
}
