//! Quick Look with the real Explorer, in a window of the test's own on a
//! folder of its own. Ignored: it opens windows and presses keys. Every key
//! is sent only with that window in front, and only that window is closed.
//! `NIGHTSKY_LOOK_SEE` names the folder its pictures go to; they're of the
//! preview alone.

// `explorer.exe` hands the folder over to Explorer and ends.
#![allow(clippy::zombie_processes)]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use nightsky_win::{input, look};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, GUITHREADINFO, HWND_MESSAGE, IsWindow, IsWindowVisible, MSG, PM_REMOVE,
    PeekMessageW, PostMessageW, RegisterClassW, SWP_NOZORDER, SetWindowPos, WM_CLOSE, WNDCLASSW, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::{PCWSTR, w};

const HOME: u16 = 0x24;
const DOWN: u16 = 0x28;
const ESC: u16 = 0x1B;
const SPACE: u16 = 0x20;
const CTRL: u16 = 0x11;
const F2: u16 = 0x71;

fn wait(ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        pump(|_| {});
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn pump(mut each: impl FnMut(&MSG)) {
    // SAFETY: this thread's own messages.
    unsafe {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            each(&m);
            DispatchMessageW(&m);
        }
    }
}

fn class(h: HWND) -> String {
    let mut name = [0u16; 64];
    // SAFETY: writes into a local buffer.
    let n = unsafe { GetClassNameW(h, &mut name) };
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}

/// Windows of a class, from the top.
fn windows_of(name: PCWSTR) -> Vec<HWND> {
    let mut out = Vec::new();
    let mut after = None;
    // SAFETY: plain queries.
    while let Ok(h) = unsafe { FindWindowExW(None, after, name, None) } {
        out.push(h);
        after = Some(h);
    }
    out
}

/// What has the keyboard, in the window in front.
fn focus() -> String {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: fills our own struct.
    let _ = unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(GetForegroundWindow(), None), &mut info) };
    class(info.hwndFocus)
}

struct Folder {
    dir: PathBuf,
    window: HWND,
}

impl Folder {
    /// The test's folder, in an Explorer window of its own, in front.
    fn open() -> Folder {
        let name = format!("look-test-{}", std::process::id());
        let dir = std::env::temp_dir().join(&name);
        std::fs::create_dir_all(dir.join("a folder/in it")).unwrap();
        let put = |n: &str, what: &[u8]| std::fs::write(dir.join(n), what).unwrap();
        put("a folder/one.txt", &[b'x'; 4000]);
        put("b main.rs", "// A small program\nfn main() {\n    let name = \"world\";\n    println!(\"Hello {name}\");\n}\n".repeat(50).as_bytes());
        put("c words.md", b"# A title\n\nSome **bold** words and `code`.\n\n- one\n- two\n\n> Said\n");
        put("d people.csv", (0..300).map(|i| format!("Person {i},Town {i},{}\n", i * 7)).collect::<String>().as_bytes());
        let pixels: Vec<u8> = (0..1600u32 * 1000).flat_map(|i| [(i % 1600 / 7) as u8, (i / 1600 / 4) as u8, 160, 255]).collect();
        nightsky_win::image::save_png(&dir.join("e picture.png"), &pixels, 1600, 1000).unwrap();
        put("f data.json", b"{\"name\":\"look\",\"list\":[1,2,3]}");
        put("g blob.bin", &[0, 1, 2, 3, 255, 0, 0, 1]);
        let before = windows_of(w!("CabinetWClass"));
        Command::new("explorer.exe").arg(&dir).spawn().unwrap();
        let until = Instant::now() + Duration::from_secs(15);
        let window = loop {
            assert!(Instant::now() < until, "Explorer never opened");
            wait(100);
            let mine = windows_of(w!("CabinetWClass")).into_iter().find(|h| {
                let mut t = [0u16; 200];
                // SAFETY: writes into a local buffer.
                let n = unsafe { GetWindowTextW(*h, &mut t) } as usize;
                !before.contains(h) && String::from_utf16_lossy(&t[..n]).contains(&name)
            });
            if let Some(h) = mine {
                break h;
            }
        };
        let f = Folder { dir, window };
        wait(1200);
        // SAFETY: moves the test's own window.
        unsafe { SetWindowPos(window, None, 120, 90, 1500, 950, SWP_NOZORDER).unwrap() };
        for _ in 0..10 {
            if f.front() {
                break;
            }
            to_front(window);
            wait(300);
        }
        assert!(f.front(), "the test's window doesn't come to the front");
        f
    }

    fn front(&self) -> bool {
        // SAFETY: a plain query.
        unsafe { GetForegroundWindow() == self.window }
    }

    /// Presses keys, only with the test's window in front.
    fn press(&self, keys: &[u16]) {
        assert!(self.front(), "something else came to the front");
        assert!(input::combo(keys));
        wait(60);
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // SAFETY: closes the test's own window.
        unsafe {
            let _ = PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0));
            let until = Instant::now() + Duration::from_secs(5);
            while IsWindow(Some(self.window)).as_bool() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Helper {
    child: Child,
    input: ChildStdin,
    said: Receiver<(Instant, String)>,
}

impl Helper {
    fn start() -> Helper {
        let mut child = Command::new(env!("CARGO_BIN_EXE_nightsky-look")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (tell, said) = channel();
        let out = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tell.send((Instant::now(), l));
            }
        });
        Helper { input: child.stdin.take().unwrap(), child, said }
    }
    fn say(&mut self, line: &str) {
        writeln!(self.input, "{line}").unwrap();
        self.input.flush().unwrap();
    }
    fn hears(&self, what: &str) -> String {
        loop {
            let (_, l) = self.said.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| panic!("never said {what}"));
            if l.contains(what) {
                return l;
            }
        }
    }
    fn quiet(&self) -> bool {
        self.said.recv_timeout(Duration::from_millis(400)).is_err()
    }
    /// Where the preview is: the window that takes the wheel over it.
    fn panel(&self) -> Option<RECT> {
        windows_of(w!("NightSky-look")).into_iter().find_map(|h| {
            let mut pid = 0;
            let mut r = RECT::default();
            // SAFETY: plain queries.
            unsafe {
                GetWindowThreadProcessId(h, Some(&mut pid));
                let style = windows::Win32::UI::WindowsAndMessaging::GetWindowLongW(h, windows::Win32::UI::WindowsAndMessaging::GWL_EXSTYLE) as u32;
                // Clicks go through the other one.
                (pid == self.child.id() && IsWindowVisible(h).as_bool() && style & 0x20 == 0 && GetWindowRect(h, &mut r).is_ok()).then_some(r)
            }
        })
    }
    /// Its memory in MB: private, and in use now.
    fn memory(&self) -> (f64, f64) {
        memory(self.child.id())
    }
}

fn memory(pid: u32) -> (f64, f64) {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut m = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    // SAFETY: a query on a process the test started.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).unwrap();
        GetProcessMemoryInfo(p, (&raw mut m).cast(), m.cb).unwrap();
    }
    (m.PrivateUsage as f64 / 1048576.0, m.WorkingSetSize as f64 / 1048576.0)
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A picture of the preview alone.
fn picture(r: RECT, name: &str) {
    let Some(dir) = std::env::var_os("NIGHTSKY_LOOK_SEE") else { return };
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    // SAFETY: copies part of the screen into a bitmap of our own.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let old = SelectObject(dc, HGDIOBJ(bitmap.0));
        BitBlt(dc, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY).unwrap();
        let mut out = std::slice::from_raw_parts(bits.cast::<u8>(), (w * h * 4) as usize).to_vec();
        out.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        nightsky_win::image::save_png(&Path::new(&dir).join(format!("{name}.png")), &out, w as u32, h as u32).unwrap();
    }
}

/// Windows lets a program that had the last input do this: so it makes one
/// that moves nothing first.
fn to_front(h: HWND) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT, SendInput};
    let nothing = [INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: MOUSEEVENTF_MOVE, ..Default::default() } } }];
    // SAFETY: an input of the right size.
    unsafe { SendInput(&nothing, size_of::<INPUT>() as i32) };
    nightsky_win::focus::bring_forward_now(h.0 as isize);
}

fn ready() {
    // SAFETY: this thread's own settings.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    // Not in the middle of someone's typing.
    let until = Instant::now() + Duration::from_secs(240);
    while input::idle_ms() < 5000 {
        assert!(Instant::now() < until, "the PC is being used");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
#[ignore = "opens an Explorer window and presses keys in it"]
fn it_follows_explorer() {
    ready();
    let f = Folder::open();
    f.press(&[HOME]);
    println!("the list has the keyboard: {}", focus() == "DirectUIHWND");

    // Started and asked at once: the slowest there is.
    let t = Instant::now();
    let mut cold = Helper::start();
    cold.say(r#"{"do":"look"}"#);
    let said = cold.hears("open");
    println!("from starting the program to its first frame: {} ms ({said})", t.elapsed().as_millis());
    wait(900);
    println!("memory with a folder's card open: {:.0} MB private, {:.0} MB in use", cold.memory().0, cold.memory().1);
    drop(cold);

    let mut helper = Helper::start();
    wait(1500);
    println!("memory at rest, never opened: {:.0} MB private, {:.0} MB in use", helper.memory().0, helper.memory().1);
    let names = ["folder", "code", "markdown", "table", "picture", "json", "blob"];
    // Opened and closed on each.
    for (i, name) in names.iter().enumerate() {
        if i > 0 {
            f.press(&[DOWN]);
        }
        assert!(helper.panel().is_none());
        helper.say(r#"{"do":"look"}"#);
        let said = helper.hears("open");
        wait(700);
        let r = helper.panel().expect("a preview");
        println!("{name}: {said}, {} × {}", r.right - r.left, r.bottom - r.top);
        picture(r, &format!("live-{name}"));
        assert!(f.front(), "the keyboard is still Explorer's");
        helper.say(r#"{"do":"look"}"#);
        helper.hears("closed");
        wait(500);
    }
    // Left open while the keyboard moves on.
    f.press(&[HOME]);
    helper.say(r#"{"do":"look"}"#);
    helper.hears("open");
    wait(500);
    let mut last = helper.panel().unwrap();
    for name in &names[1..] {
        f.press(&[DOWN]);
        wait(640);
        let r = helper.panel().unwrap_or_else(|| panic!("gone at {name}"));
        assert!(r != last, "it followed to {name}");
        last = r;
    }
    // An arrow held down: it ends on the last, however fast they went by.
    f.press(&[HOME]);
    wait(500);
    let first = helper.panel().unwrap();
    for _ in 1..names.len() - 1 {
        assert!(f.front() && input::combo(&[DOWN]));
        std::thread::sleep(Duration::from_millis(30));
    }
    wait(700);
    let r = helper.panel().unwrap();
    assert!(r != first && r.right - r.left == 700, "the one before the last is the JSON");
    picture(r, "live-held");
    f.press(&[DOWN]);
    wait(640);
    // The dial's way: a step from the app, and a turn down the page.
    helper.say(r#"{"do":"step","by":-1}"#);
    wait(640);
    assert!(helper.panel().unwrap() != last);
    f.press(&[HOME]);
    f.press(&[DOWN]);
    wait(500);
    helper.say(r#"{"do":"scroll","by":6}"#);
    wait(600);
    picture(helper.panel().unwrap(), "live-scrolled");
    println!("memory after all of them: {:.0} MB private, {:.0} MB in use", helper.memory().0, helper.memory().1);
    // Typing elsewhere in Explorer: the preview goes.
    f.press(&[CTRL, 0x46]);
    helper.hears("closed");
    wait(500);
    assert!(helper.panel().is_none());
    // And none opens from there.
    helper.say(r#"{"do":"look"}"#);
    assert!(helper.quiet());
    println!("memory closed: {:.0} MB private, {:.0} MB in use", helper.memory().0, helper.memory().1);
    f.press(&[ESC]);
    // Its input closes: it ends.
    let Helper2 { mut child, input, said } = parts(helper);
    drop(input);
    wait(500);
    assert!(child.try_wait().unwrap().is_some(), "it ends with the app");
    drop(said);
}

/// Takes a helper apart without its drop.
fn parts(h: Helper) -> Helper2 {
    let h = std::mem::ManuallyDrop::new(h);
    // SAFETY: each field is moved out once, and `h` is never dropped.
    unsafe { Helper2 { child: std::ptr::read(&h.child), input: std::ptr::read(&h.input), said: std::ptr::read(&h.said) } }
}

const MESSAGE: u32 = 0x8000 + 0x321;

/// The keys as the hook hears them, told to a window for messages only.
struct Ears(HWND);

impl Ears {
    fn new() -> Ears {
        // SAFETY: a window of the test's own.
        let mine = unsafe {
            unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> windows::Win32::Foundation::LRESULT {
                // SAFETY: passes it on unchanged.
                unsafe { DefWindowProcW(h, m, w, l) }
            }
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("look-test-ears"), ..Default::default() });
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("look-test-ears"), w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap()
        };
        look::set(true, mine.0 as isize, MESSAGE);
        wait(300);
        Ears(mine)
    }

    /// Presses keys in the test's window: what the hook told of them.
    fn press(&self, f: &Folder, keys: &[u16]) -> Vec<usize> {
        let mut out = Vec::new();
        assert!(f.front(), "a {} came to the front before {keys:x?}", class(unsafe { GetForegroundWindow() }));
        nightsky_win::alt_tab::pump_beat();
        assert!(input::combo(keys));
        let until = Instant::now() + Duration::from_millis(250);
        while Instant::now() < until {
            pump(|m| {
                if m.message == MESSAGE {
                    out.push(m.wParam.0);
                }
            });
            std::thread::sleep(Duration::from_millis(1));
        }
        out
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        look::set_open(false);
        look::set(false, 0, 0);
        // SAFETY: the test's own window.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

#[test]
#[ignore = "opens an Explorer window and presses keys in it"]
fn space_is_heard_only_on_a_file() {
    ready();
    let f = Folder::open();
    let ears = Ears::new();
    let heard = |keys: &[u16]| ears.press(&f, keys);
    heard(&[HOME]);
    assert_eq!(focus(), "DirectUIHWND");
    assert_eq!(heard(&[SPACE]), [look::TOGGLE], "a file is selected");
    assert_eq!(heard(&[0x43]), [0usize; 0]);
    assert_eq!(heard(&[SPACE]), [0usize; 0], "part of a name typed to find a file");
    wait(1300);
    assert_eq!(heard(&[SPACE]), [look::TOGGLE]);
    // A name being typed.
    assert_eq!(heard(&[F2]), [0usize; 0]);
    println!("renaming, the keyboard is in: {}", focus());
    assert_eq!(heard(&[SPACE]), [0usize; 0], "renaming");
    heard(&[ESC]);
    wait(1200);
    // The address and the search boxes.
    for (name, key) in [("address", 0x4C), ("search", 0x46)] {
        heard(&[CTRL, key]);
        wait(400);
        println!("the {name} box, the keyboard is in: {}", focus());
        assert_eq!(heard(&[SPACE]), [0usize; 0], "{name}");
        heard(&[ESC]);
        heard(&[ESC]);
        wait(1200);
    }
}

/// Space to the preview and back, as in use: the hook, what the app does
/// with what it hears, and the program.
#[test]
#[ignore = "opens an Explorer window and presses keys in it"]
fn the_whole_way() {
    ready();
    let f = Folder::open();
    let ears = Ears::new();
    let mut helper = Helper::start();
    wait(1200);
    let press = |keys: &[u16], helper: &mut Helper| {
        let heard = ears.press(&f, keys);
        for what in &heard {
            helper.say(if *what == look::TOGGLE { r#"{"do":"look"}"# } else { r#"{"do":"close"}"# });
        }
        wait(500);
        while let Ok((_, l)) = helper.said.try_recv() {
            look::set_open(l.contains("open"));
        }
        (heard, helper.panel())
    };
    press(&[HOME], &mut helper);
    press(&[DOWN], &mut helper);
    let (_, open) = press(&[SPACE], &mut helper);
    let code = open.expect("Space opens it");
    let (_, next) = press(&[DOWN], &mut helper);
    assert!(next.is_some_and(|r| r != code), "the arrows stay Explorer's, and it follows");
    let (heard, open) = press(&[ESC], &mut helper);
    assert!(heard == [look::CLOSE] && open.is_none(), "Esc closes it");
    assert_eq!(focus(), "DirectUIHWND");
    let (_, open) = press(&[SPACE], &mut helper);
    assert!(open.is_some());
    let (_, open) = press(&[SPACE], &mut helper);
    assert!(open.is_none(), "Space closes it too");
    // A rename begun with one open: it goes, and the name box has the keys.
    assert!(press(&[SPACE], &mut helper).1.is_some());
    let (heard, open) = press(&[F2], &mut helper);
    assert!(heard == [look::CLOSE] && open.is_none());
    assert_eq!(focus(), "Edit");
    assert!(press(&[SPACE], &mut helper).1.is_none(), "a space in a name is a space");
    press(&[ESC], &mut helper);
    wait(800);
    // Another window comes to the front: it goes.
    assert!(press(&[SPACE], &mut helper).1.is_some());
    // SAFETY: a small window of the test's own, shown and taken away again.
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SW_SHOW, ShowWindow, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW};
        let other = CreateWindowExW(WS_EX_TOOLWINDOW, w!("look-test-ears"), w!("look test"), WS_OVERLAPPEDWINDOW, 40, 40, 300, 200, None, None, None, None).unwrap();
        let _ = ShowWindow(other, SW_SHOW);
        to_front(other);
        wait(700);
        assert!(GetForegroundWindow() == other, "the other window came to the front");
        assert!(helper.panel().is_none(), "it goes with Explorer");
        DestroyWindow(other).unwrap();
    }
}

/// On the desktop: whatever is selected there, for a moment. Nothing of it
/// is read here or kept.
#[test]
#[ignore = "opens a preview of something on the desktop"]
fn on_the_desktop() {
    ready();
    let mut helper = Helper::start();
    wait(1200);
    // SAFETY: gives the desktop the keyboard; no window moves.
    unsafe {
        let before = GetForegroundWindow();
        let desktop = FindWindowExW(None, None, w!("Progman"), None).unwrap();
        to_front(desktop);
        wait(500);
        println!("in front: {}, the keyboard is in: {}", class(GetForegroundWindow()), focus());
        // Brought to the front this way its list hasn't the keyboard until an
        // arrow or a click goes to it.
        assert!(matches!(class(GetForegroundWindow()).as_str(), "Progman" | "WorkerW"), "the desktop didn't come to the front");
        assert!(input::combo(&[DOWN]));
        wait(300);
        println!("after an arrow: {}", focus());
        if focus() != "SysListView32" {
            to_front(before);
            println!("not tried: its icons are hidden on this PC");
            return;
        }
        assert!(look::explorer_in_front());
        helper.say(r#"{"do":"look"}"#);
        let said = helper.said.recv_timeout(Duration::from_secs(3)).map(|(_, l)| l);
        wait(600);
        println!("{said:?}, a preview: {}", helper.panel().is_some());
        helper.say(r#"{"do":"close"}"#);
        wait(500);
        assert!(helper.panel().is_none());
        to_front(before);
    }
}

struct Helper2 {
    child: Child,
    input: ChildStdin,
    said: Receiver<(Instant, String)>,
}
