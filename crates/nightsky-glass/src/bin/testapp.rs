//! Glass's test app: a classic window of its own for the live checks, so
//! they glass nothing of anyone else's. It paints what the recipes change:
//! the class background, a button-face panel, a black box, blue text and a
//! themed push button. Never shipped.
//!
//! `nightsky-glass-testapp [--title T] [--at X,Y] [--reset-on-activate] [--late PATH]`
//!
//! - `--reset-on-activate`: on each activation it sets its own backdrop
//!   "none" and a light title, as Windows Terminal does, so re-applying can
//!   be checked.
//! - `--late PATH`: the registered message `NightSky.Glass.Test.Late` loads
//!   that DLL then, for the late anti-cheat check.
//! - `NightSky.Glass.Test.Crash` ends it on a real access violation, which its
//!   own filter turns into the exit code without Windows' error report.
//! - `NightSky.Glass.Test.Reset` sets its own backdrop "none" and light title once.
#![windows_subsystem = "windows"]

use std::sync::OnceLock;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, FillRect, GetStockObject, GetSysColorBrush, BLACK_BRUSH, COLOR_BTNFACE, COLOR_WINDOW, HBRUSH, PAINTSTRUCT, SetBkMode, SetTextColor, TRANSPARENT, TextOutW};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::Controls::{CloseThemeData, DrawThemeBackground, OpenThemeData};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, IDC_ARROW, LoadCursorW, MSG, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SW_SHOW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WM_ACTIVATE, WM_DESTROY, WM_PAINT, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, PCWSTR, w};

struct Opts {
    reset_on_activate: bool,
    late: Option<String>,
    messages: [u32; 3],
}

static OPTS: OnceLock<Opts> = OnceLock::new();

/// The text colour: a plain blue, easy to find in a capture.
const BLUE: u32 = 0x00D0_4010;

fn reset_own(hwnd: HWND) {
    let none = 1u32;
    let light = 0u32;
    // SAFETY: our own window's attributes, from locals.
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &none as *const u32 as *const _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &light as *const u32 as *const _, 4);
    }
}

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let opts = OPTS.get().expect("set before the window");
    // SAFETY: our own window and its painting.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                FillRect(dc, &RECT { left: 20, top: 20, right: 300, bottom: 120 }, GetSysColorBrush(COLOR_BTNFACE));
                FillRect(dc, &RECT { left: 320, top: 20, right: 600, bottom: 120 }, HBRUSH(GetStockObject(BLACK_BRUSH).0));
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, COLORREF(BLUE));
                let text: Vec<u16> = "Glass test: readable text on glass".encode_utf16().collect();
                let _ = TextOutW(dc, 30, 150, &text);
                let theme = OpenThemeData(Some(hwnd), w!("BUTTON"));
                if !theme.is_invalid() {
                    let _ = DrawThemeBackground(theme, dc, 1 /* BP_PUSHBUTTON */, 1 /* PBS_NORMAL */, &RECT { left: 30, top: 200, right: 230, bottom: 250 }, None);
                    let _ = CloseThemeData(theme);
                }
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_ACTIVATE if opts.reset_on_activate && (w.0 & 0xFFFF) != 0 => {
                reset_own(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            m if m == opts.messages[0] => {
                // A real access violation; the filter below ends the process
                // with its code, as a crash would, without the report dialog.
                std::ptr::write_volatile(std::ptr::null_mut::<u32>().wrapping_add(4), 1);
                LRESULT(0)
            }
            m if m == opts.messages[1] => {
                reset_own(hwnd);
                LRESULT(0)
            }
            m if m == opts.messages[2] => {
                if let Some(p) = &opts.late {
                    let _ = LoadLibraryW(&HSTRING::from(p.as_str()));
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

unsafe extern "system" fn crashed(info: *const windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS) -> i32 {
    // SAFETY: the exception record Windows hands the filter.
    let code = unsafe { info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()).map_or(0xC000_0005u32, |r| r.ExceptionCode.0 as u32) };
    // SAFETY: ends our own process.
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), code) };
    1
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let title = arg("--title").unwrap_or_else(|| "Night Sky Glass test app".into());
    let at = arg("--at").and_then(|s| s.split_once(',').and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?))));
    // SAFETY: registering our own messages, class and window, then pumping.
    unsafe {
        let messages = [RegisterWindowMessageW(w!("NightSky.Glass.Test.Crash")), RegisterWindowMessageW(w!("NightSky.Glass.Test.Reset")), RegisterWindowMessageW(w!("NightSky.Glass.Test.Late"))];
        let _ = OPTS.set(Opts { reset_on_activate: args.iter().any(|a| a == "--reset-on-activate"), late: arg("--late"), messages });
        windows::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter(Some(crashed));
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = w!("NightSkyGlassTestApp");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(proc_),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as usize as *mut _),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let (x, y) = at.unwrap_or((CW_USEDEFAULT, CW_USEDEFAULT));
        let Ok(hwnd) = CreateWindowExW(WINDOW_EX_STYLE(0), class, PCWSTR(HSTRING::from(title).as_ptr()), WS_OVERLAPPEDWINDOW, x, y, 640, 420, None, None, Some(instance.into()), None) else {
            return;
        };
        let _ = ShowWindow(hwnd, SW_SHOW);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
