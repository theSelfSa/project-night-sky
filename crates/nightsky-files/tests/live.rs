//! The program on the real screen, with made-up files in a folder of the
//! test's own. Ignored: it shows windows, presses keys and moves the
//! pointer. Each key is sent only with one of its own windows in front, each
//! press of the mouse only with one of them under the pointer.
//!
//! The program keeps to that folder (`NIGHTSKY_FILES_BOX`) and has a clipboard
//! of its own. `NIGHTSKY_FILES_SEE` names the folder the pictures go to, which
//! are of its own windows alone.

// `explorer.exe` hands the folder over to Explorer and ends.
#![allow(clippy::zombie_processes)]

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::{Folder, Program, Window, text_of, wait_for};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_MOUSE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT, SendInput};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GA_ROOT, GetAncestor, GetClassNameW, GetClientRect, GetCursorPos, GetForegroundWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, HTMAXBUTTON, IsWindowVisible, IsZoomed, PostMessageW, SC_MAXIMIZE, SC_RESTORE, SMTO_ABORTIFHUNG, SWP_NOZORDER, SendMessageTimeoutW, SetCursorPos,
    SetWindowPos, SwitchToThisWindow, WM_CLOSE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_SYSCOMMAND, WindowFromPoint,
};
use windows::core::{HSTRING, PCWSTR};

const CTRL: u16 = 0x11;
const SHIFT: u16 = 0x10;
const ESC: u16 = 0x1B;
const SPACE: u16 = 0x20;
const END: u16 = 0x23;
const HOME: u16 = 0x24;
const DOWN: u16 = 0x28;
const DELETE: u16 = 0x2E;
const F10: u16 = 0x79;

fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// Not in the middle of anything: nobody has touched the PC for a while.
fn ready() {
    // SAFETY: this thread's own setting.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let until = Instant::now() + Duration::from_secs(580);
    while nightsky_win::input::idle_ms() < 90_000 {
        assert!(Instant::now() < until, "the PC is being used");
        pause(500);
    }
}

fn front() -> HWND {
    // SAFETY: a plain query, as are the others here.
    unsafe { GetForegroundWindow() }
}

fn class(h: HWND) -> String {
    let mut name = [0u16; 64];
    // SAFETY: writes into a local buffer.
    let n = unsafe { GetClassNameW(h, &mut name) };
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}

fn process(h: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: fills our own number.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

/// Presses keys, only with that window in front, or a dialog of its program.
fn press(w: &Window, keys: &[u16]) {
    let f = front();
    assert!(f == w.window || process(f) == process(w.window), "something else came to the front: {}", class(f));
    assert!(nightsky_win::input::combo(keys));
    pause(60);
}

/// Nothing of the program's takes the keyboard from the window for a while.
fn stays(w: &Window) {
    let until = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < until {
        assert_eq!(front(), w.window, "{} has the keyboard", class(front()));
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The middle of the file at `row` in the list, by its icon, on the screen.
fn row(w: &Window, at: i32) -> POINT {
    let r = w.rect();
    let s = scale(w);
    // The sidebar, then the strip, the bar and the columns' names.
    POINT { x: r.left + ((204.0 + 24.0) * s) as i32, y: r.top + ((40.0 + 44.0 + 28.0 + 28.0 * (at as f32 + 0.5)) * s) as i32 }
}

fn scale(w: &Window) -> f32 {
    // SAFETY: a plain query.
    unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(w.window) as f32 / 96.0 }
}

fn button(flags: MOUSE_EVENT_FLAGS) {
    let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, ..Default::default() } } };
    // SAFETY: one event of our own.
    unsafe { SendInput(&[i], size_of::<INPUT>() as i32) };
    pause(50);
}

fn under(p: POINT) -> HWND {
    // SAFETY: plain queries.
    unsafe { GetAncestor(WindowFromPoint(p), GA_ROOT) }
}

/// Drags from a point of one of the test's windows to one of another. Lets
/// go only over the one it's meant for.
fn drag(from: (HWND, POINT), to: (HWND, POINT)) {
    assert_eq!(under(from.1), from.0, "what's dragged is covered");
    // SAFETY: moves the pointer.
    unsafe { SetCursorPos(from.1.x, from.1.y).unwrap() };
    pause(80);
    button(MOUSEEVENTF_LEFTDOWN);
    let n = 24;
    for i in 1..=n {
        let at = POINT { x: from.1.x + (to.1.x - from.1.x) * i / n, y: from.1.y + (to.1.y - from.1.y) * i / n };
        // SAFETY: as above.
        unsafe { SetCursorPos(at.x, at.y).unwrap() };
        pause(15);
    }
    pause(250);
    let mut at = POINT::default();
    // SAFETY: fills our own struct.
    unsafe { GetCursorPos(&mut at).unwrap() };
    if under(at) != to.0 || (at.x - to.1.x).abs() > 3 {
        nightsky_win::input::combo(&[ESC]);
        button(MOUSEEVENTF_LEFTUP);
        panic!("it's over something else: not dropped");
    }
    button(MOUSEEVENTF_LEFTUP);
}

/// A window of that class that shows, of that process.
fn shown(name: &str, pid: Option<u32>) -> Option<HWND> {
    let mut after = None;
    // SAFETY: plain queries.
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, &HSTRING::from(name), PCWSTR::null()) {
            if IsWindowVisible(h).as_bool() && pid.is_none_or(|p| process(h) == p) {
                return Some(h);
            }
            after = Some(h);
        }
    }
    None
}

fn open(f: &Folder) -> (Program, Window) {
    let p = Program::start(f, true);
    let said = p.hears("open");
    println!("{said}");
    let w = p.window(&said);
    wait_for("the window to be in front", || front() == w.window);
    // SAFETY: moves the test's own window.
    unsafe { SetWindowPos(w.window, None, 60, 60, 1100, 760, SWP_NOZORDER).unwrap() };
    println!("{}", p.hears("whole"));
    pause(400);
    (p, w)
}

/// What Narrator hears of what has the keyboard.
fn spoken() -> String {
    // SAFETY: COM calls on this thread.
    unsafe {
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL).unwrap();
        ui.GetFocusedElement().and_then(|e| e.CurrentName()).map(|n| n.to_string()).unwrap_or_default()
    }
}

#[test]
#[ignore = "shows a window and presses keys in it"]
fn keys_dialogs_the_preview_and_the_menu() {
    let f = Folder::new("live");
    f.some();
    ready();
    let (p, w) = open(&f);
    let keys = w.child("NightSky-files-keys").unwrap();
    press(&w, &[END]);
    wait_for("the last file", || text_of(keys).starts_with("zebra.txt"));
    println!("narrator hears: {}", spoken());
    assert!(spoken().starts_with("zebra.txt"));
    // Copy and paste beside it, and back.
    press(&w, &[CTRL, u16::from(b'C')]);
    press(&w, &[CTRL, u16::from(b'V')]);
    stays(&w);
    p.hears("done");
    assert_eq!(std::fs::read_dir(&f.dir).unwrap().count(), 8);
    w.see("copied");
    press(&w, &[CTRL, u16::from(b'Z')]);
    stays(&w);
    p.hears("done");
    assert_eq!(std::fs::read_dir(&f.dir).unwrap().count(), 7);
    // For good asks first: no is no.
    press(&w, &[END]);
    press(&w, &[SHIFT, DELETE]);
    wait_for("Windows to ask", || front() != w.window && process(front()) == process(w.window));
    println!("asked by a window of class {}", class(front()));
    assert!(f.has("zebra.txt"));
    pause(400);
    press(&w, &[ESC]);
    p.hears("done");
    wait_for("the window again", || front() == w.window);
    assert!(f.has("zebra.txt"), "no was said");
    // The same name where it goes: Windows asks which.
    f.put("a folder/zebra.txt", b"another");
    press(&w, &[END]);
    press(&w, &[CTRL, u16::from(b'C')]);
    press(&w, &[HOME]);
    press(&w, &[0x0D]);
    wait_for("the folder", || w.title() == "a folder");
    press(&w, &[CTRL, u16::from(b'V')]);
    wait_for("Windows to ask which", || front() != w.window && process(front()) == process(w.window));
    pause(400);
    press(&w, &[ESC]);
    p.hears("done");
    wait_for("the window once more", || front() == w.window);
    assert_eq!(std::fs::read(f.dir.join("a folder/zebra.txt")).unwrap(), b"another");
    press(&w, &[0x08]);
    wait_for("the way back", || w.title() == f.name());
    // What may not be deleted: Windows says so, in front.
    let held = f.dir.join("report.csv");
    let may = |what: &[&str]| assert!(std::process::Command::new("icacls").arg(&held).args(what).output().unwrap().status.success());
    let may_in = |what: &[&str]| assert!(std::process::Command::new("icacls").arg(&f.dir).args(what).output().unwrap().status.success());
    may(&["/deny", "*S-1-1-0:(DE)"]);
    may_in(&["/deny", "*S-1-1-0:(DC)"]);
    press(&w, &[u16::from(b'R')]);
    assert!(text_of(keys).starts_with("report.csv"));
    press(&w, &[DELETE]);
    wait_for("Windows to say no", || front() != w.window && process(front()) == process(w.window));
    println!("refused by a window of class {}", class(front()));
    pause(400);
    press(&w, &[ESC]);
    p.hears("done");
    may(&["/remove:d", "*S-1-1-0"]);
    may_in(&["/remove:d", "*S-1-1-0"]);
    assert!(f.has("report.csv"));
    wait_for("the window after that", || front() == w.window);
    // Space shows it, the arrows go on, Esc closes; this window keeps the keyboard.
    press(&w, &[HOME]);
    press(&w, &[DOWN]);
    println!("on {}", text_of(keys));
    assert!(text_of(keys).starts_with("harbour.png"));
    for (i, what) in ["cold", "warm"].into_iter().enumerate() {
        let began = Instant::now();
        press(&w, &[SPACE]);
        let said = p.hears("look");
        println!("preview, {what}: {} after {} ms", said["look"], began.elapsed().as_millis());
        assert_eq!(said["look"]["said"], "open");
        assert_eq!(front(), w.window, "it keeps the keyboard");
        pause(500);
        if i == 0 {
            press(&w, &[DOWN]);
            assert!(text_of(keys).starts_with("notes.txt"));
            pause(400);
        }
        press(&w, &[ESC]);
        assert_eq!(p.hears("look")["look"]["said"], "closed");
        pause(500);
    }
    // The path, typed: the box is over what's drawn.
    press(&w, &[CTRL, u16::from(b'L')]);
    wait_for("the box", || w.child("Edit").is_some());
    w.see("path");
    press(&w, &[ESC]);
    wait_for("the box to go", || w.child("Edit").is_none());
    // Windows' menu for the file, by key; nothing in it is run.
    let began = Instant::now();
    press(&w, &[SHIFT, F10]);
    wait_for("the menu", || shown("#32768", Some(process(w.window))).is_some());
    println!("the menu after {} ms", began.elapsed().as_millis());
    press(&w, &[ESC]);
    wait_for("the menu to go", || shown("#32768", Some(process(w.window))).is_none());
    // Where Windows shows its layouts.
    let r = w.rect();
    let at = LPARAM(((r.top + (16.0 * scale(&w)) as i32) as isize) << 16 | (r.right - (69.0 * scale(&w)) as i32) as isize & 0xFFFF);
    let mut hit = 0;
    // SAFETY: asks the test's own window.
    unsafe { SendMessageTimeoutW(w.window, WM_NCHITTEST, WPARAM(0), at, SMTO_ABORTIFHUNG, 1000, Some(&mut hit)) };
    assert_eq!(hit as u32, HTMAXBUTTON);
    // The dial, as nightskyd sends it: onto the folder, in, and up.
    {
        use nightsky_win::files::{Dial, dial};
        press(&w, &[HOME]);
        dial(w.window.0 as isize, Dial::Right);
        wait_for("the dial to move", || text_of(keys).starts_with("harbour.png"));
        dial(w.window.0 as isize, Dial::Left);
        dial(w.window.0 as isize, Dial::Press);
        wait_for("the dial to open", || w.title() == "a folder");
        dial(w.window.0 as isize, Dial::Up);
        wait_for("the dial to go up", || w.title() == f.name());
    }
    // Maximized it fills the screen but for the taskbar, and comes back.
    let small = w.rect();
    w.post(WM_SYSCOMMAND, WPARAM(SC_MAXIMIZE as usize), LPARAM(0));
    // SAFETY: plain queries here and below.
    wait_for("it to be maximized", || unsafe { IsZoomed(w.window) }.as_bool());
    pause(500);
    let mut area = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let mut inside = RECT::default();
    let mut corner = POINT::default();
    // SAFETY: fills our own structs.
    unsafe {
        GetMonitorInfoW(MonitorFromWindow(w.window, MONITOR_DEFAULTTONEAREST), &mut area).unwrap();
        GetClientRect(w.window, &mut inside).unwrap();
        ClientToScreen(w.window, &mut corner).unwrap();
    }
    println!("maximized: inside {:?} {:?} of {:?}", corner, inside, area.rcWork);
    assert_eq!((corner.x, corner.y, corner.x + inside.right, corner.y + inside.bottom), (area.rcWork.left, area.rcWork.top, area.rcWork.right, area.rcWork.bottom));
    w.see("maximized");
    w.post(WM_SYSCOMMAND, WPARAM(SC_RESTORE as usize), LPARAM(0));
    wait_for("it to come back", || w.rect() == small);
    w.see("end");
    w.close();
    wait_for("it to close", || !w.there());
    println!("memory with none open: {:?} MB", p.memory());
}

/// An Explorer window on a folder of the test's, closed with this.
struct Explorer(HWND);

impl Explorer {
    fn open(dir: &Path) -> Explorer {
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        std::process::Command::new("explorer.exe").arg(dir).spawn().unwrap();
        let mut found = None;
        wait_for("Explorer", || {
            let mut after = None;
            // SAFETY: plain queries.
            unsafe {
                while let Ok(h) = FindWindowExW(None, after, windows::core::w!("CabinetWClass"), PCWSTR::null()) {
                    let mut t = [0u16; 200];
                    let n = GetWindowTextW(h, &mut t) as usize;
                    if String::from_utf16_lossy(&t[..n]).contains(&name) {
                        found = Some(h);
                        return true;
                    }
                    after = Some(h);
                }
            }
            false
        });
        Explorer(found.unwrap())
    }
}

impl Drop for Explorer {
    fn drop(&mut self) {
        // SAFETY: closes the test's own window.
        let _ = unsafe { PostMessageW(Some(self.0), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        pause(800);
    }
}

#[test]
#[ignore = "shows windows and drags files with the pointer"]
fn files_are_dragged_within_and_to_and_from_explorer() {
    let f = Folder::new("drag");
    f.some();
    // A name no other window has.
    let other = format!("files-drag-{}", std::process::id());
    std::fs::create_dir(f.dir.join(&other)).unwrap();
    ready();
    let mut start = POINT::default();
    // SAFETY: fills our own struct.
    unsafe { GetCursorPos(&mut start).unwrap() };
    let (p, w) = open(&f);
    // In the list: "a folder", the other one, harbour, notes, page, report, ridge, zebra.
    drag((w.window, row(&w, 7)), (w.window, row(&w, 0)));
    p.hears("done");
    wait_for("it in the folder", || f.has("a folder/zebra.txt") && !f.has("zebra.txt"));
    press(&w, &[CTRL, u16::from(b'Z')]);
    p.hears("done");
    wait_for("it back", || f.has("zebra.txt"));
    let e = Explorer::open(&f.dir.join(&other));
    pause(1500);
    // Side by side: ours at the left.
    let r = RECT { left: 1180, top: 60, right: 1880, bottom: 760 };
    // SAFETY: moves the test's own windows.
    unsafe {
        SetWindowPos(e.0, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER).unwrap();
        SwitchToThisWindow(w.window, true);
    }
    pause(800);
    let mut er = RECT::default();
    // SAFETY: fills our own struct.
    unsafe { GetWindowRect(e.0, &mut er).unwrap() };
    let there = POINT { x: er.left + (er.right - er.left) * 7 / 10, y: er.top + (er.bottom - er.top) * 3 / 4 };
    drag((w.window, row(&w, 3)), (e.0, there));
    wait_for("it at Explorer's", || f.has(&format!("{other}/notes.txt")) && !f.has("notes.txt"));
    println!("to Explorer: moved");
    // And back: its first file is at the top of its list.
    pause(1200);
    // SAFETY: COM calls on this thread, asking the test's own Explorer window.
    let item = unsafe {
        use windows::Win32::System::Variant::VARIANT;
        use windows::Win32::UI::Accessibility::{TreeScope_Descendants, UIA_NamePropertyId};
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL).unwrap();
        let by_name = |n: &str| ui.CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(n)).unwrap();
        let root = ui.ElementFromHandle(e.0).unwrap();
        let found = root.FindFirst(TreeScope_Descendants, &by_name("notes.txt")).or_else(|_| root.FindFirst(TreeScope_Descendants, &by_name("notes")));
        found.expect("the file in Explorer").CurrentBoundingRectangle().unwrap()
    };
    // SAFETY: as above.
    unsafe { SwitchToThisWindow(e.0, true) };
    pause(500);
    let from = POINT { x: item.left + (item.right - item.left).min(200) / 4, y: (item.top + item.bottom) / 2 };
    let into = { let r = w.rect(); POINT { x: r.left + 500, y: r.bottom - 120 } };
    drag((e.0, from), (w.window, into));
    p.hears("done");
    wait_for("it back from Explorer", || f.has("notes.txt") && !f.has(&format!("{other}/notes.txt")));
    println!("from Explorer: moved");
    drop(e);
    w.close();
    // SAFETY: the pointer goes back where it was.
    let _ = unsafe { SetCursorPos(start.x, start.y) };
}

/// Times, from a program built for release: `--release`.
#[test]
#[ignore = "shows a window, and makes a hundred thousand files"]
fn how_quick_it_is() {
    let f = Folder::new("quick");
    let pictures = std::env::var_os("NIGHTSKY_FILES_PICTURES").is_some();
    for n in [1_000usize, 10_000, 100_000] {
        let dir = f.dir.join(format!("{n}"));
        std::fs::create_dir(&dir).unwrap();
        let kinds = ["txt", "png", "pdf", "csv", "html", "zip", "rs", "md"];
        for i in 0..n {
            std::fs::write(dir.join(format!("file {i:06}.{}", kinds[i % kinds.len()])), [b'x'; 3]).unwrap();
        }
        println!("{n} files made");
    }
    let photos = f.dir.join("photos");
    std::fs::create_dir(&photos).unwrap();
    for i in 0..if pictures { 400 } else { 60 } {
        f.picture(&format!("photos/photo {i:03}.png"), 800, 600);
    }
    ready();
    for at in ["1000", "10000", "100000"] {
        // The first of them has Windows read its own files from the disk.
        for round in 0..3 {
            let p = Program::start_at(&f, &f.dir.join(at), true);
            let open = p.hears("open");
            println!("cold {at} #{round}: {:.0} ms from its start, {:.0} ms in it; whole {:.0} ms; {:?} MB", open["age"].as_f64().unwrap(), open["ms"].as_f64().unwrap(), p.hears("whole")["ms"].as_f64().unwrap(), p.memory());
            if round < 2 {
                continue;
            }
            let w = p.window(&open);
            wait_for("it to be in front", || front() == w.window);
            let r = w.rect();
            let at = LPARAM(((r.top + 400) as isize) << 16 | (r.left + 600) as isize);
            for (what, notches) in [("wheel", 3i16), ("quick wheel", 40)] {
                for _ in 0..90 {
                    w.post(WM_MOUSEWHEEL, WPARAM(((-120 * notches) as u16 as usize) << 16), at);
                    pause(16);
                }
                println!("  {what}: {}", p.hears("moved"));
            }
            println!("  after: {:?} MB", p.memory());
            for _ in 0..5 {
                let began = Instant::now();
                assert!(p.again(&f.dir.join("1000")).success());
                let asked = began.elapsed();
                let o = p.hears("open");
                println!("  warm, with the program that asks: {:.0} ms, in it {:.0} ms ({asked:?} to ask)", began.elapsed().as_secs_f64() * 1000.0, o["ms"].as_f64().unwrap());
                p.hears("whole");
                p.window(&o).close();
                pause(200);
            }
        }
    }
    let p = Program::start_at(&f, &photos, true);
    let open = p.hears("open");
    let w = p.window(&open);
    wait_for("it to be in front", || front() == w.window);
    p.hears("whole");
    let r = w.rect();
    let at = LPARAM(((r.top + 400) as isize) << 16 | (r.left + 600) as isize);
    // Ctrl and the wheel: pictures.
    w.post(WM_MOUSEWHEEL, WPARAM((120u16 as usize) << 16 | 8), at);
    w.post(WM_MOUSEWHEEL, WPARAM((120u16 as usize) << 16 | 8), at);
    pause(2500);
    for _ in 0..90 {
        w.post(WM_MOUSEWHEEL, WPARAM((-240i16 as u16 as usize) << 16), at);
        pause(16);
    }
    println!("pictures: {}", p.hears("moved"));
    pause(3000);
    println!("  after: {:?} MB", p.memory());
}
