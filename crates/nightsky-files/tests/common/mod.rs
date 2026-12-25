//! What the tests of the whole program share.
#![allow(dead_code)]

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::Value;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HDC, HGDIOBJ, SelectObject};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowRect, GetWindowTextW, IsWindow, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_CLOSE, WM_GETTEXT, WM_SETTEXT};
use windows::core::{BOOL, HSTRING, PCWSTR};

#[link(name = "user32")]
unsafe extern "system" {
    fn PrintWindow(window: HWND, dc: HDC, flags: u32) -> BOOL;
}

pub const NAME: &str = "nightsky-files-test-";

/// A folder with made-up files under the temp folder, gone after.
pub struct Folder {
    pub dir: PathBuf,
}

impl Folder {
    pub fn new(what: &str) -> Folder {
        // Pictures are written with Windows' codecs.
        // SAFETY: joins this thread to COM for as long as it lives.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let dir = std::env::temp_dir().join(format!("{NAME}{}-{what}", std::process::id()));
        std::fs::create_dir(&dir).expect("a new folder");
        Folder { dir: PathBuf::from(dir.canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\")) }
    }
    pub fn name(&self) -> String {
        self.dir.file_name().unwrap().to_string_lossy().into_owned()
    }
    pub fn put(&self, name: &str, what: &[u8]) -> PathBuf {
        let p = self.dir.join(name);
        std::fs::write(&p, what).unwrap();
        p
    }
    pub fn has(&self, name: &str) -> bool {
        self.dir.join(name).exists()
    }
    pub fn some(&self) {
        std::fs::create_dir(self.dir.join("a folder")).unwrap();
        self.put("a folder/inner.txt", b"inner");
        self.picture("harbour.png", 480, 300);
        self.picture("ridge.png", 300, 400);
        self.put("notes.txt", b"some notes");
        self.put("page.html", b"<p>hello");
        self.put("report.csv", b"a,b\n1,2\n");
        self.put("zebra.txt", b"black");
    }
    pub fn picture(&self, name: &str, w: u32, h: u32) {
        let pixels: Vec<u8> = (0..w * h).flat_map(|p| [(p % w * 255 / w) as u8, (p / w * 255 / h) as u8, 140, 255]).collect();
        nightsky_win::image::save_png(&self.dir.join(name), &pixels, w, h).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        assert!(self.name().starts_with(NAME));
        // The program lets go of it a moment after it's ended.
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.dir).is_ok() || !self.dir.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

pub fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(15);
    while !ready() {
        assert!(Instant::now() < until, "waited for {what}");
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// The program, kept to one folder, ended with this.
pub struct Program {
    child: Child,
    said: Receiver<Value>,
    folder: PathBuf,
    shown: bool,
}

fn command(folder: &Path, shown: bool) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_nightsky-files"));
    c.env("NIGHTSKY_FILES_BOX", folder).env_remove("NIGHTSKY_FILES_BOX_SHOWN");
    if shown {
        c.env("NIGHTSKY_FILES_BOX_SHOWN", "1");
    }
    c
}

impl Program {
    pub fn start(f: &Folder, shown: bool) -> Program {
        Program::start_at(f, &f.dir, shown)
    }
    pub fn start_at(f: &Folder, at: &Path, shown: bool) -> Program {
        let mut child = command(&f.dir, shown).arg(at).stdout(Stdio::piped()).spawn().unwrap();
        let (tell, said) = channel();
        let out = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tell.send(serde_json::from_str(&l).unwrap_or_default());
            }
        });
        Program { child, said, folder: f.dir.clone(), shown }
    }
    pub fn again(&self, at: &Path) -> ExitStatus {
        command(&self.folder, self.shown).arg(at).status().unwrap()
    }
    pub fn again_select(&self, at: &Path) -> ExitStatus {
        command(&self.folder, self.shown).arg("--select").arg(at).status().unwrap()
    }
    pub fn hears(&self, what: &str) -> Value {
        loop {
            let v = self.said.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("never said {what}"));
            if v["said"] == what {
                return v;
            }
        }
    }
    pub fn window(&self, said: &Value) -> Window {
        Window { window: HWND(said["window"].as_i64().unwrap() as *mut _) }
    }
    pub fn runs(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }
    /// Its memory in MB: private, and in use now.
    pub fn memory(&self) -> (f64, f64) {
        use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        let mut m = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
        // SAFETY: a query on a process the test started.
        unsafe {
            let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, self.child.id()).unwrap();
            GetProcessMemoryInfo(p, (&raw mut m).cast(), m.cb).unwrap();
        }
        let mb = |n: usize| (n as f64 / 1048576.0 * 10.0).round() / 10.0;
        (mb(m.PrivateUsage), mb(m.WorkingSetSize))
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Clone, Copy)]
pub struct Window {
    pub window: HWND,
}

impl Window {
    pub fn there(&self) -> bool {
        // SAFETY: a plain query, as below.
        unsafe { IsWindow(Some(self.window)) }.as_bool()
    }
    pub fn title(&self) -> String {
        text_of(self.window)
    }
    pub fn post(&self, message: u32, w: WPARAM, l: LPARAM) {
        post(self.window, message, w, l);
    }
    pub fn close(&self) {
        self.post(WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    pub fn child(&self, class: &str) -> Option<HWND> {
        // SAFETY: as above.
        unsafe { FindWindowExW(Some(self.window), None, &HSTRING::from(class), PCWSTR::null()) }.ok()
    }
    pub fn rect(&self) -> RECT {
        let mut r = RECT::default();
        // SAFETY: fills our own struct.
        let _ = unsafe { GetWindowRect(self.window, &mut r) };
        r
    }
    /// A picture of the window as the compositor has it, wherever it is.
    pub fn picture(&self) -> (Vec<u8>, u32, u32) {
        let r = self.rect();
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        const FULL: u32 = 2;
        // SAFETY: the window is drawn into a bitmap of our own.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let old = SelectObject(dc, HGDIOBJ(bitmap.0));
            let _ = PrintWindow(self.window, dc, FULL);
            let mut out = std::slice::from_raw_parts(bits.cast::<u8>(), (w * h * 4) as usize).to_vec();
            out.chunks_exact_mut(4).for_each(|p| p[3] = 255);
            SelectObject(dc, old);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            let _ = DeleteDC(dc);
            (out, w as u32, h as u32)
        }
    }
    pub fn see(&self, name: &str) {
        if let Some(dir) = std::env::var_os("NIGHTSKY_FILES_SEE") {
            std::thread::sleep(Duration::from_millis(250));
            let (p, w, h) = self.picture();
            nightsky_win::image::save_png(&Path::new(&dir).join(format!("window {name}.png")), &p, w, h).unwrap();
        }
    }
}

pub fn post(window: HWND, message: u32, w: WPARAM, l: LPARAM) {
    // SAFETY: a message to a window of the program the test started.
    unsafe { PostMessageW(Some(window), message, w, l).unwrap() };
}

/// A window's text, asked of the window itself.
pub fn text_of(window: HWND) -> String {
    let mut t = [0u16; 400];
    // SAFETY: writes into a local buffer.
    unsafe {
        let mut n = 0;
        SendMessageTimeoutW(window, WM_GETTEXT, WPARAM(t.len()), LPARAM(t.as_mut_ptr() as isize), SMTO_ABORTIFHUNG, 2000, Some(&mut n));
        if n == 0 {
            n = GetWindowTextW(window, &mut t).max(0) as usize;
        }
        String::from_utf16_lossy(&t[..n])
    }
}

pub fn set_text(window: HWND, text: &str) {
    let t = HSTRING::from(text);
    // SAFETY: the text outlives the call.
    unsafe { SendMessageTimeoutW(window, WM_SETTEXT, WPARAM(0), LPARAM(t.as_ptr() as isize), SMTO_ABORTIFHUNG, 2000, None) };
}
