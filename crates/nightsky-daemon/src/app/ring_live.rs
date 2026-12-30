//! The right button for real, over a made-up folder in an Explorer window of
//! the test's own: the hook, the helper, the menu and Explorer's own menu
//! under it, wired as the app wires them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use nightsky_ipc::menu::{Ask as Look, Place, Say};
use nightsky_win::{alt_tab, drop_menu, focus, hold};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::context::{Known, options};
use super::drop_ring;
use crate::island::menu::view::Stand;
use crate::island::menu::{Ask, Claim, Hand, MenuSaid, MenuShow, Round};
use crate::island::strips;
use crate::menu_helper::{Heard, Helper};

const HOLD: u32 = WM_APP + 77;
type At = (i32, i32);

static DROPS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

fn heard(h: isize) {
    drop_menu::hide(h);
    DROPS.lock().unwrap().push(h);
}

fn mouse(flags: MOUSE_EVENT_FLAGS) {
    let i = [INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, dwExtraInfo: hold::TEST, ..Default::default() } } }];
    // SAFETY: an input of the right size.
    unsafe { SendInput(&i, size_of::<INPUT>() as i32) };
}

/// As a hand moves it: only putting it there is nothing the hook counts.
fn go(at: At) {
    // SAFETY: plain queries, and an input of the right size.
    unsafe {
        let far = |v: i32, all: i32| (v * 65536 + all / 2) / all;
        let (dx, dy) = (far(at.0, GetSystemMetrics(SM_CXSCREEN)), far(at.1, GetSystemMetrics(SM_CYSCREEN)));
        let i = [INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, dwExtraInfo: hold::TEST, ..Default::default() } } }];
        SendInput(&i, size_of::<INPUT>() as i32);
    }
}

fn windows_of(class: windows::core::PCWSTR) -> Vec<isize> {
    let mut all = Vec::new();
    let mut h = HWND::default();
    // SAFETY: walks the windows of a class.
    while let Ok(next) = unsafe { FindWindowExW(None, Some(h), class, None) } {
        all.push(next.0 as isize);
        h = next;
    }
    all
}

/// Windows' own menus in sight: open, and not made see-through.
fn native() -> usize {
    let clear = |h: isize| {
        let mut alpha = 255u8;
        let mut how = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        // SAFETY: a plain query into locals.
        unsafe { GetLayeredWindowAttributes(HWND(h as *mut _), None, Some(&mut alpha), Some(&mut how)) }.is_ok() && how.contains(LWA_ALPHA) && alpha == 0
    };
    windows_of(windows::core::w!("#32768")).into_iter().filter(|h| drop_menu::is_open(*h) && !clear(*h)).count()
}

/// The longest one of Windows' menus was in sight, in millionths of a second,
/// by looking all the time.
static LONGEST: AtomicU32 = AtomicU32::new(0);
static LOOKING: AtomicBool = AtomicBool::new(true);

fn keep_looking() {
    std::thread::spawn(|| {
        let mut since: Option<Instant> = None;
        while LOOKING.load(Ordering::Relaxed) {
            if native() > 0 {
                let seen = since.get_or_insert_with(Instant::now).elapsed().as_micros() as u32;
                LONGEST.fetch_max(seen.max(1), Ordering::Relaxed);
            } else {
                since = None;
            }
            std::thread::yield_now();
        }
    });
}

/// Where the files of the test's window are, by name.
fn spots(own: isize, names: &[&str]) -> Option<Vec<At>> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Accessibility::*;
    // SAFETY: reads the test's own window.
    unsafe {
        let reader: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        let root = reader.ElementFromHandle(HWND(own as *mut _)).ok()?;
        let item = reader.CreatePropertyCondition(UIA_ClassNamePropertyId, &windows::Win32::System::Variant::VARIANT::from("UIItem")).ok()?;
        let all = root.FindAll(TreeScope_Descendants, &item).ok()?;
        names
            .iter()
            .map(|name| {
                (0..all.Length().ok()?).find_map(|i| {
                    let e = all.GetElement(i).ok()?;
                    let r = e.CurrentBoundingRectangle().ok()?;
                    e.CurrentName().ok()?.to_string().starts_with(name).then_some((r.left + 30, (r.top + r.bottom) / 2))
                })
            })
            .collect()
    }
}

/// A part of the test's own window as it's on screen.
fn look(r: RECT) -> Vec<u8> {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let mut out = vec![0u8; (w * h * 4) as usize];
    // SAFETY: a copy of a part of the screen into memory of our own.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bmp.into());
        let _ = BitBlt(dc, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY);
        SelectObject(dc, old);
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        GetDIBits(dc, bmp, 0, h as u32, Some(out.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
    }
    out.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
    out
}

/// The app and the island, as far as the right button needs them.
struct Bench {
    own: isize,
    files: RECT,
    menu: Stand,
    said: Receiver<MenuSaid>,
    helper: Helper,
    heard: Receiver<Heard>,
    events: Vec<(hold::Event, Instant)>,
    told: Vec<(MenuSaid, Instant)>,
    place: Option<Place>,
    at: At,
    id: u32,
    /// Held or not, once it's one or the other.
    go: Option<bool>,
    open: bool,
    /// Explorer's own, under ours.
    under: Option<isize>,
    /// How many of those have had ours.
    taken: usize,
    /// When ours was up.
    up: Option<Instant>,
    last: Instant,
    shots: Vec<strips::Frame>,
}

impl Bench {
    /// Runs it all until `done`, or the time is up.
    fn run(&mut self, ms: u64, mut done: impl FnMut(&mut Self) -> bool) -> bool {
        let until = Instant::now() + Duration::from_millis(ms);
        loop {
            alt_tab::pump_beat();
            let mut msg = MSG::default();
            // SAFETY: this thread's own messages.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == HOLD {
                        if let Some(e) = hold::Event::read(msg.wParam.0, msg.lParam.0) {
                            self.on(e);
                        }
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            while let Ok(Heard::Said(say)) = self.heard.try_recv() {
                if let Say::Looked { id, place } = say {
                    if id == self.id {
                        self.place = place;
                        self.open_ring();
                    }
                }
            }
            let drop = (!self.open && self.under.is_none()).then(|| DROPS.lock().unwrap().get(self.taken).copied()).flatten();
            if let Some(h) = drop {
                let theirs = drop_menu::read(h);
                assert!(drop_menu::is_drop(&theirs), "it's the one for files let go of");
                hold::take_presses();
                self.under = Some(h);
                self.taken += 1;
                let mut p = POINT::default();
                // SAFETY: fills a local point.
                let _ = unsafe { GetCursorPos(&mut p) };
                self.show("Drop", (p.x, p.y), drop_ring::lines(&theirs), Round { held: false, drop: Some(h) });
            }
            self.menu.turn(self.last.elapsed().as_secs_f32().min(0.05));
            self.last = Instant::now();
            while let Ok(s) = self.said.try_recv() {
                self.told.push((s, Instant::now()));
                match s {
                    MenuSaid::Opened(_) => self.up = Some(Instant::now()),
                    MenuSaid::Failed(_) => panic!("it couldn't be shown"),
                    MenuSaid::Chosen { line, .. } => {
                        if let Some(h) = self.under.take() {
                            hold::over();
                            drop_menu::choose(h, drop_ring::path(line as usize)[0]);
                        }
                    }
                    MenuSaid::Closed(_) => {
                        self.open = false;
                        hold::over();
                        if let Some(h) = self.under.take().filter(|h| drop_menu::is_open(*h)) {
                            drop_menu::cancel(h);
                        }
                    }
                }
            }
            if done(self) {
                return true;
            }
            if Instant::now() > until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    fn wait(&mut self, ms: u64) {
        self.run(ms, |_| false);
    }

    fn on(&mut self, e: hold::Event) {
        use hold::Event::*;
        self.events.push((e, Instant::now()));
        match e {
            Pressed(x, y) => {
                self.id += 1;
                (self.place, self.go, self.at) = (None, None, (x, y));
                self.helper.ask(Look::Look { id: self.id, top: self.own, at: Some((x, y)) });
            }
            Tap | Held(..) => {
                self.go = Some(e != Tap);
                self.open_ring();
            }
            Up => self.menu.show(MenuShow::Hand(Hand::LetGo)),
            Left | Other => self.menu.show(MenuShow::Hand(Hand::Press)),
            Scroll(far) => self.menu.show(MenuShow::Hand(Hand::Scroll(far))),
            Gone | Drag | Dropped => {}
        }
    }

    fn open_ring(&mut self) {
        let Some((held, p)) = self.go.zip(self.place.clone()).filter(|_| !self.open) else { return };
        let none = HashMap::new();
        let lines = options(&p, false, &Known { lines: None, behind: &none, full: false, shelf: true, on_start: false, pressed: true });
        self.show("File", self.at, lines, Round { held, drop: None });
    }

    fn show(&mut self, title: &str, at: At, lines: Vec<crate::island::menu::Line>, round: Round) {
        self.open = true;
        self.menu.show(MenuShow::Open(Box::new(Ask { id: self.id, title: title.into(), at, lines, claim: Claim::default(), lets_forward: 0, round: Some(round) })));
    }

    /// Ready for the next, with the test's window in front.
    fn next(&mut self) {
        assert!(!self.open && !self.menu.open(), "the last one closed");
        assert_eq!(native(), 0, "nothing of Windows' is open");
        self.wait(700);
        let longest = LONGEST.swap(0, Ordering::Relaxed);
        println!("  Windows' own was in sight for {:.2} ms at most", f64::from(longest) / 1000.0);
        assert!(longest < 4000, "nobody saw anything of Windows'");
        DROPS.lock().unwrap().clear();
        self.taken = 0;
        self.events.clear();
        self.told.clear();
        (self.under, self.up, self.place) = (None, None, None);
        self.bring_it_forward();
    }

    fn bring_it_forward(&mut self) {
        let own = self.own;
        assert!(
            self.run(4000, |_| {
                mouse(MOUSEEVENTF_MOVE);
                focus::bring_forward_now(own);
                nightsky_win::window::front() == Some(own)
            }),
            "the test's window is in front"
        );
    }

    fn put(&mut self, at: At) {
        assert_eq!(hold::files_at(at.0, at.1), Some(self.own), "over the test's own window");
        go(at);
        self.wait(30);
    }

    /// The right button down and up, and how long ours took to be up after it.
    fn tap(&mut self, at: At, what: &str) {
        self.put(at);
        mouse(MOUSEEVENTF_RIGHTDOWN);
        self.wait(70);
        mouse(MOUSEEVENTF_RIGHTUP);
        let let_go = Instant::now();
        assert!(self.run(1500, |b| b.up.is_some()), "{what}: ours opened");
        println!("{what}: up {:.0} ms after the click", (self.up.unwrap() - let_go).as_secs_f64() * 1000.0);
    }

    fn onto(&mut self, name: &str) {
        let at = self.menu.option(name).unwrap_or_else(|| panic!("no {name}"));
        for _ in 0..3 {
            go(at);
            self.wait(20);
        }
        assert_eq!(self.menu.lit().as_deref(), Some(name));
    }

    fn click(&mut self) {
        mouse(MOUSEEVENTF_LEFTDOWN);
        self.wait(40);
        mouse(MOUSEEVENTF_LEFTUP);
    }

    fn key(&mut self, key: VIRTUAL_KEY) {
        if self.under.is_some() {
            // Explorer's menu has it, in front of a window of its own or the test's.
            let front = nightsky_win::window::front().unwrap_or(0);
            assert_eq!(drop_ring::owner(front), drop_ring::owner(self.own), "keys go to Explorer's menu only, not to {}", focus::class(front));
        }
        assert!(self.open);
        if self.under.is_none() {
            let front = nightsky_win::window::front().unwrap_or(0);
            assert_eq!(focus::class(front), "NightSky-menu", "our menu has the keyboard; heard {:?}, told {:?}", self.events, self.told);
        }
        for up in [false, true] {
            let i = [INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } } }];
            // SAFETY: an input of the right size.
            unsafe { SendInput(&i, size_of::<INPUT>() as i32) };
        }
        self.wait(120);
    }

    fn closes(&mut self, what: &str) {
        assert!(self.run(1500, |b| !b.open), "{what}: it closed");
    }

    fn chose(&self) -> bool {
        self.told.iter().any(|(s, _)| matches!(s, MenuSaid::Chosen { .. }))
    }

    /// Dragged with the right button from one place to another.
    fn drag(&mut self, from: At, to: At, what: &str) {
        self.put(from);
        mouse(MOUSEEVENTF_RIGHTDOWN);
        self.wait(40);
        // Out to the side and back: straight there is too little for a drag.
        for k in 1..=14 {
            let side = if k <= 7 { k } else { 14 - k } * 30;
            go((from.0 + (to.0 - from.0) * k / 14 + side, from.1 + (to.1 - from.1) * k / 14));
            self.wait(18);
        }
        self.wait(150);
        assert!(!self.open, "{what}: it's a drag, not a hold; heard {:?}", self.events);
        mouse(MOUSEEVENTF_RIGHTUP);
        let let_go = Instant::now();
        assert!(self.run(1500, |b| b.up.is_some()), "{what}: ours opened; heard {:?}", self.events);
        println!("{what}: up {:.0} ms after letting go", (self.up.unwrap() - let_go).as_secs_f64() * 1000.0);
        self.wait(250);
        assert!(self.under.is_some_and(drop_menu::is_open), "{what}: Explorer's own is still open under it");
    }

    fn shot(&mut self) {
        self.wait(500);
        self.shots.push(strips::Frame { pixels: look(self.files), ms: 1.0, mark: strips::Mark::Still });
    }
}

struct Gone(isize, PathBuf, POINT);

impl Drop for Gone {
    fn drop(&mut self) {
        hold::watch_hold(false, 0, 0);
        mouse(MOUSEEVENTF_RIGHTUP);
        // SAFETY: the pointer back, and the test's own window closed.
        unsafe {
            let _ = SetCursorPos(self.2.x, self.2.y);
            let _ = PostMessageW(Some(HWND(self.0 as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(100));
            if std::fs::remove_dir_all(&self.1).is_ok() {
                break;
            }
        }
    }
}

/// An Explorer window of the test's own, in front, on a folder of made-up files.
fn window_on(files: &[&str]) -> Gone {
    // SAFETY: this program's own setting, COM for this thread, and plain queries.
    let (idle, home) = unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        let mut l = LASTINPUTINFO { cbSize: 8, dwTime: 0 };
        let _ = GetLastInputInfo(&mut l);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        (windows::Win32::System::SystemInformation::GetTickCount().wrapping_sub(l.dwTime), p)
    };
    assert!(idle > 60_000 || std::env::var_os("NIGHTSKY_ALONE").is_some(), "someone is at the PC ({idle} ms)");
    let name = format!("nightsky-ring-test-{}", std::process::id());
    let dir = std::env::temp_dir().join(&name);
    std::fs::create_dir_all(dir.join("into")).unwrap();
    for f in files {
        std::fs::write(dir.join(f), "made by a test").unwrap();
    }
    let class = windows::core::w!("CabinetWClass");
    let before = windows_of(class);
    std::process::Command::new("explorer.exe").arg("/n,").arg(&dir).spawn().unwrap();
    let own = (0..150)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(100));
            windows_of(class).into_iter().find(|h| !before.contains(h) && focus::title(*h).starts_with(&name))
        })
        .expect("the test's window");
    let gone = Gone(own, dir, home);
    // SAFETY: places the test's own window.
    let _ = unsafe { SetWindowPos(HWND(own as *mut _), None, 300, 200, 1500, 1000, SWP_NOZORDER | SWP_NOACTIVATE) };
    let in_front = (0..40).any(|_| {
        mouse(MOUSEEVENTF_MOVE);
        focus::bring_forward_now(own);
        std::thread::sleep(Duration::from_millis(100));
        nightsky_win::window::front() == Some(own)
    });
    assert!(in_front, "the test's window is in front");
    std::thread::sleep(Duration::from_millis(1000));
    gone
}

/// Empty space in it.
const SPACE: At = (1150, 720);

/// Everything the right button needs, over a window of the test's own.
fn bench() -> (Gone, Bench, HWND) {
    let exe = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join("nightsky-menu.exe");
    assert!(exe.is_file(), "build nightsky-menu first");
    let gone = window_on(&["made.txt"]);
    let own = gone.0;
    // SAFETY: a hidden window of this thread's.
    let me = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.unwrap();
    let space = SPACE;
    assert_eq!(hold::files_at(space.0, space.1), Some(own), "its files are there");
    let files = files_of(space);
    let (tx, said) = channel();
    let (htx, heard_say) = channel();
    let theme = std::env::var("NIGHTSKY_THEME").unwrap_or_else(|_| "mobile-suit".into());
    let mut b = Bench {
        own,
        files,
        menu: Stand::new(&theme, move |s| _ = tx.send(s)),
        said,
        helper: Helper::new(exe, move |h| _ = htx.send(h)).unwrap(),
        heard: heard_say,
        events: Vec::new(),
        told: Vec::new(),
        place: None,
        at: (0, 0),
        id: 100,
        go: None,
        open: false,
        under: None,
        taken: 0,
        up: None,
        last: Instant::now(),
        shots: Vec::new(),
    };
    b.helper.warm(Duration::ZERO);
    b.wait(2500);
    hold::hear_tests();
    hold::click_opens(true);
    hold::watch_hold(true, me.0 as isize, HOLD);
    b.wait(300);
    (gone, b, me)
}

/// The part of it the files are in.
fn files_of(at: At) -> RECT {
    let mut files = RECT::default();
    // SAFETY: plain queries of the test's own window.
    unsafe {
        let mut h = WindowFromPoint(POINT { x: at.0, y: at.1 });
        while !h.is_invalid() && focus::class(h.0 as isize) != "SHELLDLL_DefView" {
            h = GetParent(h).unwrap_or_default();
        }
        GetWindowRect(h, &mut files).unwrap();
    }
    files
}

#[test]
#[ignore = "clicks and drags files of its own in an Explorer window of its own"]
fn the_right_button_opens_ours_and_never_windows() {
    let (gone, mut b, _) = bench();
    let (own, dir) = (gone.0, gone.1.clone());
    let space = SPACE;
    let files = b.files;
    keep_looking();
    let pid = drop_ring::owner(own);
    let watch = drop_menu::Watch::new(pid, heard).unwrap();
    let [made, into] = spots(own, &["made", "into"]).expect("the test's files on screen")[..] else { panic!() };

    // Clicks. Nothing is run: what's chosen only closes it.
    for (what, at, option) in [("a file", made, "Rename"), ("a folder", into, "Open"), ("empty space", space, "Refresh"), ("a file again", made, "Copy")] {
        b.next();
        b.tap(at, what);
        b.shot();
        b.onto(option);
        b.click();
        b.closes(what);
        assert!(b.chose(), "{what}: {option} was chosen");
        assert_eq!(hold::files_at(at.0, at.1), Some(own), "{what}: what fades is in nobody's way");
    }
    b.next();
    b.tap(made, "a double right click");
    mouse(MOUSEEVENTF_RIGHTDOWN);
    b.wait(50);
    mouse(MOUSEEVENTF_RIGHTUP);
    b.wait(500);
    assert!(b.open, "the second click changed nothing");
    b.key(VK_ESCAPE);
    b.closes("Esc");
    assert!(!b.chose());

    // Held, pointed and let go.
    b.next();
    b.put(space);
    mouse(MOUSEEVENTF_RIGHTDOWN);
    assert!(b.run(1500, |b| b.up.is_some()), "held: ours opened; heard {:?}", b.events);
    b.wait(200);
    b.onto("Refresh");
    mouse(MOUSEEVENTF_RIGHTUP);
    b.closes("held");
    assert!(b.chose(), "letting go chose it");

    // Files let go of: nothing comes of the first three.
    let there = |f: &str| dir.join(f).exists();
    b.next();
    b.drag(made, into, "a drag, let go in the middle");
    b.shot();
    b.click();
    b.closes("the middle");
    b.next();
    b.drag(made, into, "a drag, then Esc");
    b.key(VK_ESCAPE);
    b.closes("Esc");
    b.next();
    b.drag(made, into, "a drag, then a click beside it");
    b.put((space.0 + 300, space.1 + 100));
    b.click();
    b.closes("beside it");
    b.wait(500);
    let left = std::fs::read_dir(&dir).unwrap().count() + std::fs::read_dir(dir.join("into")).unwrap().count();
    assert!(there("made.txt") && left == 2, "nothing happened to the file, and nothing was made of it");
    // Lit, then left: Enter does nothing.
    b.next();
    b.drag(made, into, "a drag, a line lit and left, then Enter");
    b.onto("Move here");
    b.wait(100);
    for _ in 0..3 {
        go(into);
        b.wait(40);
    }
    assert_eq!((b.menu.lit(), b.under.and_then(drop_menu::highlighted)), (None, None));
    b.key(VK_RETURN);
    b.closes("Enter on nothing");
    b.wait(300);
    assert!(there("made.txt") && !there("into/made.txt"), "it stayed");
    b.next();
    b.drag(made, into, "a drag, then Copy here");
    b.onto("Copy here");
    b.wait(100);
    assert_eq!(b.under.and_then(drop_menu::highlighted), b.menu.option("Copy here").and(Some(b.under.map(|h| drop_menu::read(h).iter().position(|l| l.id == 1).unwrap()).unwrap())), "Explorer's own is on the same line");
    b.click();
    b.closes("Copy here");
    assert!(b.run(3000, |_| there("into/made.txt")) && there("made.txt"), "it was copied");
    // Explorer may still have the copy open for a moment.
    assert!(b.run(3000, |_| std::fs::remove_file(dir.join("into/made.txt")).is_ok()), "the copy is let go of");
    b.next();
    b.drag(made, into, "a drag, then by the keys");
    for _ in 0..8 {
        if b.menu.lit().as_deref() == Some("Move here") {
            break;
        }
        b.key(VK_DOWN);
        println!("  Explorer's own is on line {:?}, ours on {:?}", b.under.and_then(drop_menu::highlighted), b.menu.lit());
    }
    assert_eq!(b.menu.lit().as_deref(), Some("Move here"), "ours follows the keys");
    b.key(VK_RETURN);
    b.closes("Enter");
    assert!(b.run(3000, |_| there("into/made.txt") && !there("made.txt")), "it was moved");
    b.wait(700);
    // Nothing known of what's there in time: Windows has the click after all.
    b.next();
    drop(watch);
    b.wait(300);
    LOOKING.store(false, Ordering::Relaxed);
    b.put(space);
    mouse(MOUSEEVENTF_RIGHTDOWN);
    b.wait(60);
    // As if the helper had said nothing.
    b.id += 1;
    b.place = None;
    mouse(MOUSEEVENTF_RIGHTUP);
    b.wait(300);
    assert!(b.up.is_none() && native() == 0);
    hold::give_back();
    let began = Instant::now();
    let came = b.run(2000, |_| native() > 0 || !windows_of(windows::core::w!("Microsoft.UI.Content.PopupWindowSiteBridge")).is_empty());
    println!("given back: Windows' own came {came} after {:.0} ms", began.elapsed().as_secs_f64() * 1000.0);
    for h in windows_of(windows::core::w!("#32768")) {
        drop_menu::cancel(h);
    }
    b.wait(600);
    if let Some(to) = strips::dir() {
        let size = ((files.right - files.left) as u32, (files.bottom - files.top) as u32);
        strips::save(&to, "ring-live.png", &b.shots, size, 2, 1.0, 1, [0; 3]);
    }
}

/// Every theme's, over real files, with a list open. Its lines are made up.
#[test]
#[ignore = "opens menus over an Explorer window of its own, and keeps pictures of its files (needs NIGHTSKY_PREVIEW_DIR)"]
fn every_theme_on_screen_for_a_look() {
    let Some(to) = strips::dir() else { return };
    let names: Vec<String> = (1..=24).map(|n| format!("Made up {n:02}.txt")).collect();
    let _gone = window_on(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let at = (980, 700);
    let files = files_of(at);
    let crop = RECT { left: at.0 - 250, top: at.1 - 260, right: at.0 + 510, bottom: at.1 + 300 };
    assert!(crop.left >= files.left && crop.top >= files.top && crop.right <= files.right && crop.bottom <= files.bottom, "only the test's own files are in it");
    let line = |id: u32, name: &str, icon: &'static str| crate::island::menu::Line::new(id, name).icon(icon);
    let lines = || {
        let apps = vec![line(20, "Open with Code", "code"), line(21, "Add to an archive", "archive"), line(22, "Scan it", "shield"), line(23, "Edit in Notepad", "rename")];
        let with = vec![line(30, "Notepad", "component"), line(31, "Code", "code")];
        vec![
            line(1, "Open", "open"),
            line(2, "Open with", "apps").count(with.len()).behind(with),
            line(3, "Cut", "cut"),
            line(4, "Copy", "copy"),
            line(5, "Rename", "rename"),
            line(6, "Apps", "component").count(apps.len()).behind(apps),
            line(7, "More", "more"),
            line(8, "Delete", "bin").careful(),
        ]
    };
    let mut shots = Vec::new();
    for theme in ["graphite", "washi", "mobile-suit", "neo-tokyo", "sortie", "arc", "section", "bridge"] {
        go(at);
        let (tx, said) = channel();
        let mut menu = Stand::new(theme, move |s| _ = tx.send(s));
        let run = |menu: &mut Stand, ms: u64| {
            let until = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < until {
                let mut msg = MSG::default();
                // SAFETY: this thread's own messages.
                while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                    // SAFETY: as above.
                    unsafe { DispatchMessageW(&msg) };
                }
                menu.turn(0.008);
                std::thread::sleep(Duration::from_millis(8));
            }
        };
        menu.show(MenuShow::Open(Box::new(Ask { id: 1, title: "File".into(), at, lines: lines(), claim: Claim::default(), lets_forward: 0, round: Some(Round::default()) })));
        run(&mut menu, 300);
        go(menu.option("Apps").unwrap());
        run(&mut menu, 900);
        assert!(menu.open() && matches!(said.try_recv(), Ok(MenuSaid::Opened(1))));
        shots.push(strips::Frame { pixels: look(crop), ms: 1.0, mark: strips::Mark::Still });
        menu.show(MenuShow::Close);
        run(&mut menu, 400);
    }
    strips::save(&to, "ring-themes.png", &shots, ((crop.right - crop.left) as u32, (crop.bottom - crop.top) as u32), 2, 1.0, 1, [0; 3]);
}

/// From the settings to the screen: the menu and the wheel keep their own look
/// while everything else turns, and turn with it when they have none.
#[test]
#[ignore = "opens a menu and a wheel over an Explorer window of its own"]
fn a_part_with_its_own_look_keeps_it_on_screen() {
    use crate::island::{Island, Show, sample_wheel};
    let _gone = window_on(&["one.txt"]);
    let at = (980, 700);
    let files = files_of(at);
    // SAFETY: plain queries.
    let middle = unsafe { (GetSystemMetrics(SM_CXSCREEN) / 2, GetSystemMetrics(SM_CYSCREEN) / 2) };
    let round = |at: At, r: i32| RECT { left: at.0 - r, top: at.1 - r, right: at.0 + r, bottom: at.1 + r };
    let (menu, wheel) = (round(at, 150), round(middle, 90));
    for crop in [menu, wheel] {
        assert!(crop.left >= files.left && crop.top >= files.top && crop.right <= files.right && crop.bottom <= files.bottom, "only the test's own files are in it");
    }
    let config = |theme: &str, own: bool| {
        let parts = if own { "[appearance.parts.menu]\ntheme = \"washi\"\nmode = \"light\"\n[appearance.parts.wheel]\ntheme = \"washi\"\nmode = \"light\"\n" } else { "" };
        nightsky_engine::Config::parse(&format!("[island]\ndashboard = false\nshelf = false\n[appearance]\ntheme = \"{theme}\"\nmode = \"dark\"\n{parts}")).unwrap()
    };
    let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
    let apart = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.len() as f64;
    for own in [true, false] {
        go((at.0 + 400, at.1));
        let island = Island::start(crate::app::island_options(&config("graphite", own)));
        wait(900);
        // Each of them before the rest turns, and after.
        let mut seen = Vec::new();
        for theme in [None, Some("sortie")] {
            if let Some(theme) = theme {
                island.show(Show::LookTurns { to: Box::new(crate::paths::looks(&config(theme, own))), after: 0, ms: 300 });
                wait(700);
            }
            let lines = ["Open", "Copy", "Rename", "More"].iter().zip(1..).map(|(name, id)| crate::island::menu::Line::new(id, name)).collect();
            island.show(Show::Menu(MenuShow::Open(Box::new(Ask { id: 1, title: "File".into(), at, lines, claim: Claim::default(), lets_forward: 0, round: Some(Round::default()) }))));
            wait(900);
            let m = look(menu);
            island.show(Show::Menu(MenuShow::Close));
            wait(500);
            island.show(Show::Wheel(sample_wheel(&config("graphite", own))));
            wait(1100);
            let w = look(wheel);
            island.show(Show::WheelEnd { chosen: false });
            wait(700);
            seen.push((m, w));
        }
        let (m, w) = (apart(&seen[0].0, &seen[1].0), apart(&seen[0].1, &seen[1].1));
        println!("its own look {own}: the menu changed by {m:.1}, the wheel by {w:.1}");
        if let Some(to) = strips::dir() {
            let frame = |pixels: &[u8]| strips::Frame { pixels: pixels.to_vec(), ms: 1.0, mark: strips::Mark::Still };
            strips::save(&to, &format!("own-menu-{own}.png"), &[frame(&seen[0].0), frame(&seen[1].0)], (300, 300), 2, 1.0, 1, [0; 3]);
            strips::save(&to, &format!("own-wheel-{own}.png"), &[frame(&seen[0].1), frame(&seen[1].1)], (180, 180), 2, 1.0, 1, [0; 3]);
        }
        for d in [m, w] {
            assert!(if own { d < 0.5 } else { d > 2.0 }, "own {own}: {d:.1}");
        }
    }
}

#[test]
#[ignore = "clicks over an Explorer window of its own"]
fn the_keyboard_is_always_had_and_esc_closes_it() {
    let (_gone, mut b, _) = bench();
    let made = spots(b.own, &["made"]).expect("the test's file on screen")[0];
    let mut without = 0;
    for round in 0..24 {
        b.next();
        b.tap(if round % 4 < 2 { SPACE } else { made }, "a click");
        if round % 2 == 1 {
            mouse(MOUSEEVENTF_RIGHTDOWN);
            b.wait(50);
            mouse(MOUSEEVENTF_RIGHTUP);
        }
        b.wait(200);
        let front = nightsky_win::window::front().unwrap_or(0);
        let class = focus::class(front);
        if class != "NightSky-menu" {
            without += 1;
            println!("  round {round}: {class} has the keyboard (the test's own: {}); {:?}", front == b.own, b.told);
            b.menu.show(MenuShow::Close);
        } else {
            b.key(VK_ESCAPE);
        }
        if !b.run(1000, |b| !b.open) {
            without += 1;
            println!("  round {round}: Esc didn't close it; front {}, open {}, {:?}, {:?}", focus::class(nightsky_win::window::front().unwrap_or(0)), b.menu.open(), b.events, b.told);
            b.menu.show(MenuShow::Close);
            b.closes("closed");
        }
    }
    assert_eq!(without, 0);
}
