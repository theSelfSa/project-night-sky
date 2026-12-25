//! The box you type in: Windows' own, so writing with an input method, undo
//! while typing and Narrator are all as everywhere.

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AddFontMemResourceEx, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DeleteObject, GetDC, GetTextExtentPoint32W, HBRUSH, HDC, HFONT, OUT_DEFAULT_PRECIS, ReleaseDC, SelectObject, SetBkColor, SetTextColor,
};
use windows::Win32::UI::Controls::{EM_REPLACESEL, EM_SETLIMITTEXT, EM_SETMARGINS, EM_SETSEL};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus, VK_CONTROL, VK_SHIFT};
use windows::Win32::UI::Shell::{SHACF_AUTOAPPEND_FORCE_ON, SHACF_AUTOSUGGEST_FORCE_OFF, SHACF_FILESYS_DIRS, SHAutoComplete};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, EC_LEFTMARGIN, EC_RIGHTMARGIN, ES_AUTOHSCROLL, GetWindowTextLengthW, GetWindowTextW, MSG, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetWindowPos, WINDOW_EX_STYLE, WINDOW_STYLE, WM_KEYDOWN, WM_SETFONT, WS_CHILD, WS_VISIBLE,
};
use windows::core::{HSTRING, w};

use nightsky_paint::Look;

use crate::browser::{Field, Typing, vk};
use crate::place::Rect;

/// What a key in the box came to.
pub enum Key {
    /// The box takes it as it is.
    Its,
    /// Done with here.
    Taken,
    Enter,
    Leave,
}

pub struct Edit {
    pub window: HWND,
    field: Field,
    font: HFONT,
    brush: HBRUSH,
    ink: COLORREF,
    back: COLORREF,
    /// A line's height in it, in pixels.
    line: i32,
    scale: f32,
}

fn bgr(rgb: u32) -> COLORREF {
    COLORREF((rgb & 0xFF) << 16 | rgb & 0xFF00 | rgb >> 16 & 0xFF)
}

/// Project Night Sky's own font is in the program, where Windows' box can't see it
/// until it's told.
fn own_font() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let n = 0u32;
        // SAFETY: the font's bytes live as long as the program.
        unsafe { AddFontMemResourceEx(nightsky_paint::UI_REGULAR.as_ptr().cast(), nightsky_paint::UI_REGULAR.len() as u32, None, &n) };
    });
}

impl Edit {
    /// Opens the box in `parent`, with the keyboard in it.
    pub fn open(parent: HWND, t: &Typing, look: &Look, scale: f32) -> Option<Edit> {
        own_font();
        // SAFETY: windows and drawing objects of our own, let go of in `drop`.
        unsafe {
            let px = (13.5 * scale).round() as i32;
            let font = CreateFontW(-px, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, &HSTRING::from(look.ui.as_str()));
            let dc = GetDC(Some(parent));
            let old = SelectObject(dc, font.into());
            let mut size = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &[u16::from(b'A'), u16::from(b'g')], &mut size);
            SelectObject(dc, old);
            ReleaseDC(Some(parent), dc);
            let window = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), &HSTRING::from(t.text.as_str()), WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32), 0, 0, 10, 10, Some(parent), None, None, None).ok()?;
            let e = Edit { window, field: t.field, font, brush: CreateSolidBrush(bgr(look.raise)), ink: bgr(look.ink), back: bgr(look.raise), line: size.cy.max(px), scale };
            SendMessageW(window, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(0)));
            SendMessageW(window, EM_SETMARGINS, Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize)), Some(LPARAM(0)));
            SendMessageW(window, EM_SETLIMITTEXT, Some(WPARAM(32_000)), None);
            if t.field == Field::Path && crate::bounds::boxed().is_none() {
                let _ = SHAutoComplete(window, SHACF_FILESYS_DIRS | SHACF_AUTOAPPEND_FORCE_ON | SHACF_AUTOSUGGEST_FORCE_OFF);
            }
            e.place(t.at);
            let _ = SetFocus(Some(window));
            SendMessageW(window, EM_SETSEL, Some(WPARAM(t.select.0)), Some(LPARAM(t.select.1 as isize)));
            Some(e)
        }
    }

    /// Where it is, given the room it has in the window.
    pub fn place(&self, at: Rect) {
        let inset = if self.field == Field::Name { 6.0 } else { 0.0 };
        let s = self.scale;
        let mid = (at.y + at.h / 2.0) * s;
        let y = (mid - self.line as f32 / 2.0).round() as i32;
        // SAFETY: our own window.
        let _ = unsafe { SetWindowPos(self.window, None, ((at.x + inset) * s).round() as i32, y, ((at.w - inset * 2.0) * s).round() as i32, self.line, SWP_NOZORDER | SWP_NOACTIVATE) };
    }

    /// Windows asks in what colours it's drawn.
    pub fn colours(&self, dc: HDC) -> LRESULT {
        // SAFETY: the context Windows handed us for this.
        unsafe {
            SetTextColor(dc, self.ink);
            SetBkColor(dc, self.back);
        }
        LRESULT(self.brush.0 as isize)
    }

    /// Looks at a message that's for the box before it gets it.
    pub fn key(&self, m: &MSG) -> Key {
        if m.message != WM_KEYDOWN {
            return Key::Its;
        }
        // SAFETY: plain queries and messages to our own window.
        unsafe {
            let held = |k: u16| GetKeyState(i32::from(k)) < 0;
            match m.wParam.0 as u16 {
                vk::RETURN => Key::Enter,
                vk::ESCAPE => Key::Leave,
                // In the filter, down is where what it found is.
                vk::DOWN if self.field == Field::Filter => Key::Enter,
                vk::TAB => Key::Taken,
                vk::BACK if held(VK_CONTROL.0) && !held(VK_SHIFT.0) && self.field != Field::Path => {
                    self.word_back();
                    Key::Taken
                }
                _ => Key::Its,
            }
        }
    }

    /// Ctrl+Backspace takes a word, which Windows' box doesn't do by itself.
    fn word_back(&self) {
        use windows::Win32::UI::Controls::EM_GETSEL;
        let (mut from, mut to) = (0u32, 0u32);
        // SAFETY: our own window; it writes to our own numbers.
        unsafe { SendMessageW(self.window, EM_GETSEL, Some(WPARAM(&raw mut from as usize)), Some(LPARAM(&raw mut to as isize))) };
        if from == to {
            let units: Vec<u16> = text(self.window).encode_utf16().take(from as usize).collect();
            let space = |u: &u16| *u == 32;
            let kept = units.iter().rposition(|u| !space(u)).and_then(|end| units[..end].iter().rposition(space)).map_or(0, |i| i + 1);
            from = kept as u32;
        }
        // SAFETY: as above.
        unsafe {
            SendMessageW(self.window, EM_SETSEL, Some(WPARAM(from as usize)), Some(LPARAM(to as isize)));
            SendMessageW(self.window, EM_REPLACESEL, Some(WPARAM(1)), Some(LPARAM(w!("").as_ptr() as isize)));
        }
    }
}

/// What's typed in a box.
pub fn text(window: HWND) -> String {
    // SAFETY: writes into a buffer of the length asked for.
    unsafe {
        let mut all = vec![0u16; GetWindowTextLengthW(window).max(0) as usize + 1];
        let n = GetWindowTextW(window, &mut all).max(0) as usize;
        String::from_utf16_lossy(&all[..n])
    }
}

/// The box's window goes: not from `drop`, as it tells its parent, who may
/// hold this.
pub fn close(e: Edit) {
    let Edit { window, font, brush, .. } = e;
    // SAFETY: all our own, and let go of once.
    unsafe {
        let _ = DestroyWindow(window);
        let _ = DeleteObject(font.into());
        let _ = DeleteObject(brush.into());
    }
}

/// A window's inside, in pixels.
pub fn inside(window: HWND) -> RECT {
    let mut r = RECT::default();
    // SAFETY: fills our own struct.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(window, &mut r) };
    r
}
