//! Videos and pages popped out of a browser: picture-in-picture windows that
//! float on top of everything.
//!
//! - Firefox and Zen: a window of class `MozillaDialogClass` that stays on top
//!   (no other dialog of theirs does).
//! - Chromium (Chrome, Edge, Brave, Vivaldi): every window is
//!   `Chrome_WidgetWin_1`, so a pop-out is one that stays on top and can't be
//!   maximised. A video's is titled "Picture in picture" in the browser's
//!   language; a page's (document picture-in-picture, as video calls use) takes
//!   its page's title.

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetWindowLongW, IsWindowVisible, WS_EX_TOPMOST, WS_MAXIMIZEBOX};
use windows::core::BOOL;

/// What floats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One video, in the browser's own player window.
    Video,
    /// A page of its own (document picture-in-picture): its keys are the page's.
    Page,
}

impl Kind {
    /// The word an app entry matches it by (`match.pop_out`).
    pub fn name(self) -> &'static str {
        match self {
            Kind::Video => "video",
            Kind::Page => "page",
        }
    }
}

/// Which browser family made it: their pop-outs take different keys and
/// have different buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Firefox,
    Chromium,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PopOut {
    pub hwnd: isize,
    /// The browser's file name (`zen.exe`, `chrome.exe`).
    pub exe: String,
    pub title: String,
    pub kind: Kind,
    pub family: Family,
}

/// A Chromium video pop-out's title, `IDS_PICTURE_IN_PICTURE_TITLE_TEXT`, in
/// each language Chrome 146 (resource 13040) and Edge 158 (resource 15371)
/// ship, read from their installed `Locales/*.pak` files.
pub const CHROMIUM_VIDEO_TITLES: &[&str] = &[
    "Attēls attēlā", "Ảnh trong ảnh", "Beeld-in-beeld", "Bild im Bild", "Bild-am-Bild", "Bild-i-bild",
    "Bild-in-Bild", "Bilde i bilde", "Bilde-i-bilde", "Bilete i bilete", "Billede i billede",
    "Dealbh am broinn dealbh", "Ecrã no ecrã", "Figurë brenda figurës", "Gambar dalam gambar",
    "Gambar-dalam-gambar", "Hình trong hình", "Image en incrustation", "Imagem na imagem",
    "Imagen con imagen incrustada", "Imagen en imagen", "Imagine în imagine", "Imatge dins d'imatge",
    "Imatge en imatge", "Imatge sobre imatge", "Imaxe en imaxe", "Immagine nell'immagine", "Integreret billede",
    "Kuva kuvassa", "Kép a képben", "Llun mewn llun", "Mode\u{a0}PIP (Picture-in-Picture)", "Mynd í mynd",
    "Obraz v obraze", "Obraz v\u{a0}obraze", "Obraz w obrazie", "Obraz w\u{a0}obrazie", "PIP 모드",
    "Pantaila txikia", "Pantalla en pantalla", "Pencere içinde pencere", "Picha ndani ya picha",
    "Pictiúr i bpictiúr", "Picture in picture", "Picture-in-picture", "Pikitia ki rō pikitia", "Pilt pildis",
    "Prent in prent", "Prent-in-prent", "Resim içinde resim", "Rikchayninman rikchaynin", "Scherm-in-scherm",
    "Slika u slici", "Slika v sliki", "Stampa fi stampa", "Vaizdas vaizde", "Şəkildə şəkil",
    "Εικόνα μέσα σε εικόνα", "Картина в картина", "Картина в картината", "Картинка в картинке",
    "Картинка в картинці", "Рәсемдә рәсем", "Слика во слика", "Слика у слици", "Сурет ішіндегі сурет",
    "תמונה בתוך תמונה", "תמונה-בתוך-תמונה", "تصویر در تصویر", "تصویر میں تصویر", "تصویردرتصویر", "رەسىمدە رەسىم",
    "صورة داخل صورة", "نافذة ضمن النافذة", "चित्र-इन-चित्", "चित्रात-चित्र", "तस्विरमा तस्विर", "पिक्चर इन पिक्चर",
    "पिक्चर में पिक्चर", "চিত্ৰৰ ভিতৰত চিত্ৰ", "ছবিতে ছবি", "ছবির-মধ্যে-ছবি", "ਤਸਵੀਰ ਵਿੱਚ ਤਸਵੀਰ", "ચિત્રમાં ચિત્ર",
    "ଛବି ରେ ଛବି", "படத்திற்குள் படம்", "பிக்ச்சர்-இன்-பிக்ச்சர்", "చిత్రంలో చిత్రం", "ಚಿತ್ರದಲ್ಲಿ ಚಿತ್ರ",
    "ചിത്രം ചിത്രം", "ചിത്രത്തിനുള്ളിലെ ചിത്രം", "การแสดงภาพซ้อนภาพ", "ภาพต่อภาพ", "ຮູບຕໍ່ຮູບ", "სურათის სურათში",
    "ስዕል በስዕል ውስጥ", "በሥዕል ውስጥ ሥዕል", "ម៉ូដ\u{200b}រូបភាពនៅ\u{200b}ក្នុង\u{200b}រូបភាព", "ピクチャ イン ピクチャ",
    "ピクチャー イン ピクチャー", "子母畫面", "画中画", "화면 속 화면",
];

/// What a window is, from what Windows says of it: a pop-out, and which kind,
/// or not one. Only for a browser's windows.
pub fn classify(class: &str, title: &str, topmost: bool, maximizable: bool) -> Option<(Kind, Family)> {
    if !topmost {
        return None;
    }
    match class {
        "MozillaDialogClass" => Some((Kind::Video, Family::Firefox)),
        // A menu or tooltip has no title; a browser window can be maximised.
        "Chrome_WidgetWin_1" if !maximizable && !title.trim().is_empty() => {
            let video = CHROMIUM_VIDEO_TITLES.contains(&title.trim());
            Some((if video { Kind::Video } else { Kind::Page }, Family::Chromium))
        }
        _ => None,
    }
}

/// The window, if it's a pop-out of one of these browsers (file names).
pub fn of(hwnd: isize, browsers: &[String]) -> Option<PopOut> {
    let window = HWND(hwnd as *mut _);
    // SAFETY: plain window queries; a stale handle reads as nothing.
    let (style, ex, visible) = unsafe { (GetWindowLongW(window, GWL_STYLE) as u32, GetWindowLongW(window, GWL_EXSTYLE) as u32, IsWindowVisible(window).as_bool()) };
    if !visible || ex & WS_EX_TOPMOST.0 == 0 {
        return None;
    }
    let class = crate::focus::class(hwnd);
    if class != "MozillaDialogClass" && class != "Chrome_WidgetWin_1" {
        return None;
    }
    let exe = crate::focus::exe_of_window(hwnd);
    if !browsers.iter().any(|b| b.eq_ignore_ascii_case(&exe)) {
        return None;
    }
    let title = crate::focus::title(hwnd);
    let (kind, family) = classify(&class, &title, true, style & WS_MAXIMIZEBOX.0 != 0)?;
    Some(PopOut { hwnd, exe, title, kind, family })
}

/// Every pop-out of these browsers now.
pub fn all(browsers: &[String]) -> Vec<PopOut> {
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> BOOL {
        // SAFETY: `param` points at the state below for the whole enumeration.
        let (found, browsers) = unsafe { &mut *(param.0 as *mut (Vec<PopOut>, &[String])) };
        if let Some(p) = of(hwnd.0 as isize, browsers) {
            found.push(p);
        }
        BOOL(1)
    }
    let mut state: (Vec<PopOut>, &[String]) = (Vec::new(), browsers);
    // SAFETY: the callback only touches `state`, which outlives the call.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut state as *mut (Vec<PopOut>, &[String]) as isize));
    }
    state.0
}

/// The pop-out's own Back to tab button, by UI Automation id (Firefox: the
/// button's HTML id) or class (Chromium: the view's class, as its name is in
/// the browser's language). It selects the video's tab and brings its window
/// up.
pub fn back_to_tab_buttons(family: Family) -> &'static [&'static str] {
    match family {
        Family::Firefox => &["unpip"],
        // The video pop-out's, then the page pop-out's.
        Family::Chromium => &["OverlayWindowBackToTabButton", "BackToTabButton"],
    }
}

/// Chromium's Close button: a video pop-out's pauses as it closes (as
/// Firefox's Ctrl+W does); a page pop-out's only closes.
pub const CHROMIUM_CLOSE_BUTTON: &str = "CloseImageButton";

#[cfg(test)]
mod tests {
    use super::{CHROMIUM_VIDEO_TITLES, Family, Kind, classify};

    #[test]
    fn a_pop_out_is_known_by_its_window() {
        // Zen and Firefox: their dialog class, on top.
        assert_eq!(classify("MozillaDialogClass", "Picture-in-Picture", true, false), Some((Kind::Video, Family::Firefox)));
        assert_eq!(classify("MozillaDialogClass", "Print", false, false), None);
        // Chrome and Edge, as seen in Chrome 146: on top, no maximise box.
        assert_eq!(classify("Chrome_WidgetWin_1", "Picture in picture", true, false), Some((Kind::Video, Family::Chromium)));
        assert_eq!(classify("Chrome_WidgetWin_1", "Bild im Bild", true, false), Some((Kind::Video, Family::Chromium)));
        assert_eq!(classify("Chrome_WidgetWin_1", "ピクチャー イン ピクチャー", true, false), Some((Kind::Video, Family::Chromium)));
        // A page's pop-out has its page's title.
        assert_eq!(classify("Chrome_WidgetWin_1", "Team call", true, false), Some((Kind::Page, Family::Chromium)));
        // The browser itself, even one titled like a pop-out, or pinned on top.
        assert_eq!(classify("Chrome_WidgetWin_1", "Picture in picture", false, true), None);
        assert_eq!(classify("Chrome_WidgetWin_1", "Picture in picture - Google Chrome", true, true), None);
        // A menu or tooltip: no title.
        assert_eq!(classify("Chrome_WidgetWin_1", "", true, false), None);
        assert_eq!(classify("Chrome_RenderWidgetHostHWND", "Picture in picture", true, false), None);
    }

    #[test]
    fn every_chromium_title_is_one_line_and_once() {
        let mut seen = std::collections::HashSet::new();
        for t in CHROMIUM_VIDEO_TITLES {
            assert!(!t.is_empty() && t.trim() == *t && !t.contains('\n'), "{t:?}");
            assert!(seen.insert(*t), "twice: {t}");
        }
        assert!(CHROMIUM_VIDEO_TITLES.len() >= 100);
    }
}

#[cfg(test)]
mod live_tests {
    #[test]
    #[ignore = "lists the pop-outs open on this PC (reads windows only)"]
    fn open_pop_outs_are_found() {
        let browsers: Vec<String> = ["zen.exe", "firefox.exe", "chrome.exe", "msedge.exe", "brave.exe", "vivaldi.exe", "opera.exe"].map(String::from).into();
        for p in super::all(&browsers) {
            println!("{:#x} {} {:?} {:?} {:?}", p.hwnd, p.exe, p.kind, p.family, p.title);
        }
    }

    #[test]
    #[ignore = "presses Back to tab in the test pop-out named by NIGHTSKY_TEST_POP_OUT (a window handle)"]
    fn back_to_tab_is_pressed_in_a_test_pop_out() {
        let Some(hwnd) = std::env::var("NIGHTSKY_TEST_POP_OUT").ok().and_then(|h| isize::from_str_radix(h.trim_start_matches("0x"), 16).ok()) else { return };
        let browsers: Vec<String> = ["chrome.exe", "msedge.exe", "zen.exe"].map(String::from).into();
        let p = super::of(hwnd, &browsers).expect("a pop-out");
        let pressed = crate::window::press_button(hwnd, super::back_to_tab_buttons(p.family), std::time::Duration::from_secs(2));
        println!("{:?} {:?}: {pressed:?}", p.kind, p.family);
        assert_eq!(pressed, Some(true));
    }
}
